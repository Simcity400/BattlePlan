use crate::common;

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

pub(crate) struct Dir {
    pub(crate) path: PathBuf,
    draw: bool,
}

impl Dir {
    pub(crate) fn command(&self) -> Command {
        let mut command = program();
        command.env("BATTLEPLAN_AGENT_DIR", self.path.join("agent"));
        if !self.draw {
            command.env("BATTLEPLAN_HEADLESS_NO_DRAW", "1");
        }
        command
    }

    pub(crate) fn recording(&self) -> PathBuf {
        let path = self.path.join("campaign.battleplan");
        common::cached_fixture_recording(&path, dashboard_base::test_fixtures::CAMPAIGN, 48);
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = self.command().args(["session", "stop", "--all"]).output();
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub(crate) fn dir(name: &str) -> Dir {
    static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let made = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("battleplan-agent-{name}-{}-{made}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    Dir { path: root, draw: true }
}

pub(crate) fn state_only(name: &str) -> Dir {
    let mut root = dir(name);
    root.draw = false;
    root
}

fn program() -> Command {
    let mut command = Command::new(common::battleplan());
    command.env("BATTLEPLAN_CLI_SHIM", "1");
    command.env("BATTLEPLAN_BUNDLED_FONTS", "1");
    command.env("BATTLEPLAN_TEST_SHADER_CACHE", std::env::temp_dir().join("battleplan-test-shaders"));
    command
}

#[test]
fn a_build_for_tests_never_takes_the_users_own_folders() {
    let (tests, temp) = (platform::Folders::from_env(), std::path::absolute(std::env::temp_dir()).unwrap());
    for folder in [tests.config(), tests.data(), tests.cache(), Ok(recorder_forms::local_cache::cache_root())] {
        let folder = folder.unwrap();
        assert!(folder.starts_with(&temp), "{} is not a folder of the tests", folder.display());
    }
    if !cfg!(debug_assertions) {
        return;
    }

    let root = dir("someones-home");
    let home = root.path.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let (variable, config, local) = if cfg!(windows) { ("USERPROFILE", "AppData/Roaming", "AppData/Local") } else { ("HOME", ".config", ".cache") };
    let mut command = Command::new(common::battleplan());
    command.args(["session", "list"]).env("BATTLEPLAN_CLI_SHIM", "1").env_remove("BATTLEPLAN_AGENT_DIR").env(variable, &home);
    let output = command.envs(platform::redirect(&home.join(config), &home.join(local))).output().expect("the program starts");
    let said = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert!(!output.status.success() && said.contains("is the user's own folder"), "it stops by name: {said}");
    assert_eq!(common::files_in(&home), Vec::<PathBuf>::new(), "it leaves nothing there");
}

pub(crate) fn cli(root: &Dir, args: &[&str]) -> (Output, Value) {
    let output = root.command().args(args).output().expect("the program starts");
    let reply = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| panic!("{args:?} replies with one JSON envelope: {e}\n{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)));
    declared(&reply);
    (output, reply)
}

pub(crate) fn declared(reply: &Value) {
    let error = &reply["error"];
    if let (Some(code), Some(command)) = (error["code"].as_str(), reply["command"].as_str().and_then(app_agent::registry::find)) {
        let known = command.known_errors();
        let (_, class, _) = known.iter().find(|(known, ..)| *known == code).unwrap_or_else(|| panic!("`{}` answers {code}, which its schema doesn't list: {reply}", command.name));
        assert_eq!(error["class"], class.name(), "{code}'s class is the one its schema gives");
    }
}

pub(crate) fn ok(root: &Dir, args: &[&str]) -> Value {
    let (output, reply) = cli(root, args);
    assert!(output.status.success() && reply["ok"] == true, "{args:?}: {reply}");
    let defs = app_agent::registry::defs();
    app_agent::validate::check(&reply, &json!({ "$ref": "#/$defs/Envelope" }), &defs).unwrap_or_else(|why| panic!("{args:?}: the envelope breaks its schema: {why}"));
    let command = app_agent::registry::find(reply["command"].as_str().unwrap()).unwrap();
    app_agent::validate::check(&reply["result"], &(command.result)(), &defs).unwrap_or_else(|why| panic!("{args:?}: the result breaks {}'s schema: {why}
{reply}", command.name));
    reply["result"].clone()
}

#[cfg(windows)]
#[test]
fn dev_commands_reports_hotjoin_evidence_without_changing_player_rates() {
    use dashboard_base::test_fixtures::{CAMPAIGN, records, source};
    use replay_capture_spool::spool::Record;
    use replay_recording::command_packet::{Actor, Batch, Category, Event, Kind, Origin, Packet, Span};
    use replay_recording::control::ControlRecord;

    let _guard = common::recording_readers();
    let root = state_only("hotjoin-commands");
    let path = root.path.join("hotjoin.battleplan");
    let mut input = records(1, vec![source(1, 0, None), source(1, 1, None)]);
    let kind = |id, name: &str, category| Kind { id, token: id, name: name.into(), category };
    let event = |qpc, kind, player, sequence, paused| Event {
        qpc, hour: 1, kind, player, sequence, paused, actor: 0, command_country: None, origin: Origin::Unresolved,
    };
    let minute = 600_000_000;
    let first = Batch {
        kinds: vec![
            kind(1, "CPostHotJoinCommand", Category::Session),
            kind(2, "CReadyAfterHotJoinCommand", Category::Session),
            kind(3, "order", Category::Army),
        ],
        actors: vec![Actor { id: 1, player: 4, country: 9001, since_qpc: 0, at_qpc: 0, name: b"Player".to_vec(), tag: vec![] }],
        spans: vec![Span { hour: 0, from_qpc: 0, to_qpc: minute, paused: false, speed: Some(2), complete: true }],
        events: vec![Event { actor: 1, hour: 0, origin: Origin::PlayerOrder, command_country: Some(9001), ..event(1, 3, 4, 1, false) }],
        ..Default::default()
    };
    let second = Batch {
        spans: vec![
            Span { hour: 1, from_qpc: minute, to_qpc: minute + 10, paused: true, speed: Some(2), complete: true },
            Span { hour: 1, from_qpc: minute + 10, to_qpc: minute * 2 + 10, paused: false, speed: Some(2), complete: true },
        ],
        events: vec![event(minute + 1, 1, 4, 2, true), event(minute + 2, 2, 4, 3, true), event(minute + 11, 2, 9, 4, false)],
        ..Default::default()
    };
    for (ordinal, batch) in [first, second].into_iter().enumerate() {
        let packet = Packet::pack(1, 5, 7, ordinal as u64, batch.spans[0].from_qpc, batch.spans.last().unwrap().to_qpc, 0, &batch).unwrap();
        input.push(Record::Control(ControlRecord::PlayerCommands { session: 1, packet: Box::new(packet) }));
    }
    replay_live::fixtures::record(&path, recorder_derive::writers(), CAMPAIGN, &[input]).unwrap();
    let output = root.command().args(["dev", "commands"]).arg(&path).output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
    let report: Value = serde_json::from_str(stdout.lines().next().unwrap()).unwrap();
    let analysis = &report["analysis"];
    let markers = analysis["hotjoin_commands"].as_array().unwrap();
    assert_eq!(markers.len(), 3);
    assert_eq!(markers[0]["command"], "CPostHotJoinCommand");
    assert_eq!(markers[1]["command"], "CReadyAfterHotJoinCommand");
    assert_eq!(markers[2], json!({
        "session": 1, "capture": 5, "world": 7, "branch": report["branch"], "hour": 1,
        "qpc": minute + 11, "paused": false, "command": "CReadyAfterHotJoinCommand", "player_key": 9, "sequence": 4
    }));
    assert_eq!(analysis["unattributed_commands"], 0);
    assert_eq!(analysis["clock"].as_array().unwrap().len(), 2);
    let player = &analysis["players"][0];
    assert_eq!(player["commands"], 1);
    assert_eq!(player["paused_orders"], 0);
    assert_eq!(player["apm"], 0.5);
}

#[test]
fn campaign_clock_and_changes_follow_the_selected_history_across_a_reload() {
    use dashboard_base::test_fixtures::{CAMPAIGN, records, source};
    use replay_capture_spool::spool::Record;
    use replay_data::rows::{ClockRow, TableId, TableRows};
    use replay_frame::frame::TableView;
    use replay_recording::branches::{BranchReason, Parentage};
    use replay_recording::command_packet::{Batch, Category, Kind, Packet, Span};
    use replay_recording::control::ControlRecord;

    let _guard = common::recording_readers();
    let root = state_only("campaign-clock");
    let segment = |branch, hours: std::ops::Range<i32>, packet_start: u64, spans: Vec<Span>| {
        let frames = hours.map(|hour| {
            let mut frame = source(branch, hour, None);
            let clock = ClockRow { hour, unit: Some(hour), ..Default::default() };
            frame.tables[TableId::Clock.index()] = TableView::Complete(TableRows::Clock(vec![clock])).into();
            frame
        }).collect();
        let mut input = records(branch, frames);
        if branch == 2 {
            input.remove(0);
            let Record::BranchStart(load) = &mut input[0] else { unreachable!() };
            load.session = 1;
            load.reason = BranchReason::LoadSignal;
            load.loaded_hour = Some(load.first_hour);
            load.parent = Parentage::Probable { branch: 1, hour: load.first_hour };
        }
        let kinds = vec![Kind { id: 1, token: 1, name: "pause".into(), category: Category::Session }];
        let batch = Batch { spans, kinds, ..Default::default() };
        let packet = Packet::pack(branch, 1, branch, 0, packet_start * 10_000_000, batch.spans.last().unwrap().to_qpc, 0, &batch).unwrap();
        input.push(Record::Control(ControlRecord::PlayerCommands { session: 1, packet: Box::new(packet) }));
        input
    };
    let span = |hour, from: u64, to: u64, paused, speed| Span {
        hour, from_qpc: from * 10_000_000, to_qpc: to * 10_000_000, paused, speed: Some(speed), complete: true,
    };
    let original = || segment(1, 0..4, 0, vec![
        span(0, 0, 10, false, 2), span(1, 10, 15, true, 2), span(1, 15, 20, false, 2),
        span(2, 20, 80, true, 2), span(3, 80, 100, false, 2),
    ]);
    let loaded = |packet_start| segment(2, 2..5, packet_start, vec![
        span(2, 120, 125, false, 2), span(3, 125, 128, true, 2),
        span(3, 128, 130, false, 2), span(4, 130, 135, false, 3),
    ]);
    let reading = |path: &std::path::Path, name: &str, branch: &str, hour: &str| {
        let data = ok(&root, &["data", "read", path.to_str().unwrap(), name, "--branch", branch, "--hour", hour]);
        data["readings"][0].clone()
    };
    let read = |path: &std::path::Path, name: &str, branch: &str, hour: &str| reading(path, name, branch, hour)["rows"].clone();

    let rehost = root.path.join("rehost.battleplan");
    replay_live::fixtures::record(&rehost, recorder_derive::writers(), CAMPAIGN, &[original(), loaded(100)]).unwrap();
    let clock = read(&rehost, "players.clock", "1", "4");
    assert_eq!(&clock[0].as_array().unwrap()[2..], &[json!(35), json!(27), json!(8), json!(2), json!(1), json!("Complete")]);
    let log = reading(&rehost, "players.clock-changes", "1", "4");
    assert!(log["notes"]["refused"].is_null(), "{log}");
    let times: Vec<_> = log["rows"].as_array().unwrap().iter().map(|row| row[3].clone()).collect();
    assert_eq!(times, [30, 28, 25, 15, 10]);

    let rewind = root.path.join("rewind.battleplan");
    replay_live::fixtures::record(&rewind, recorder_derive::writers(), CAMPAIGN, &[original(), loaded(120)]).unwrap();
    assert_eq!(read(&rewind, "players.clock", "0", "3")[0][2], 100);
    assert_eq!(read(&rewind, "players.clock", "1", "1")[0][2], 20);
    let clock = read(&rewind, "players.clock", "1", "4");
    assert_eq!(clock[0][0], "0", "{clock}");
    for (column, expected) in [(2, 35), (3, 27), (4, 8), (5, 2), (6, 1)] {
        assert_eq!(clock[0][column]["partial"], expected, "{clock}");
    }
    let log = reading(&rewind, "players.clock-changes", "1", "4");
    assert!(log["notes"]["refused"].is_object(), "{log}");
    let changes = &log["rows"];
    assert_eq!(changes.as_array().unwrap().len(), 5);
    for (row, expected) in [30, 28, 25].into_iter().enumerate() {
        assert_eq!(changes[row][3]["partial"], expected, "{changes}");
    }
    assert_eq!(changes[3][3], 15);
    assert_eq!(changes[4][3], 10);

    for lost in [0, 1] {
        let path = root.path.join(format!("waiting-{lost}.battleplan"));
        let mut waiting = original();
        for (ordinal, from, to, dropped) in [(1, 100, 110, lost), (2, 110, 120, 0)] {
            let packet = Packet::pack(1, 1, 1, ordinal, from * 10_000_000, to * 10_000_000, dropped, &Batch::default()).unwrap();
            waiting.push(Record::Control(ControlRecord::PlayerCommands { session: 1, packet: Box::new(packet) }));
        }
        replay_live::fixtures::record(&path, recorder_derive::writers(), CAMPAIGN, &[waiting, loaded(120)]).unwrap();
        let clock = read(&path, "players.clock", "1", "4");
        if lost == 0 {
            assert_eq!(clock[0][7], "Complete");
        } else {
            assert_eq!(clock[0][7]["partial"], "Incomplete");
        }
    }

    let joined = root.path.join("joined.battleplan");
    let before = segment(1, 0..2, 0, vec![span(0, 0, 10, false, 2), span(1, 10, 15, true, 2)]);
    let after = segment(2, 1..3, 15, vec![span(1, 15, 18, true, 2), span(1, 18, 20, false, 2), span(2, 20, 30, false, 2)]);
    replay_live::fixtures::record(&joined, recorder_derive::writers(), CAMPAIGN, &[before, after]).unwrap();
    assert_eq!(read(&joined, "players.clock", "1", "1")[0][2], 20);
    let clock = read(&joined, "players.clock", "1", "2");
    assert_eq!(&clock[0].as_array().unwrap()[2..], &[json!(30), json!(22), json!(8), json!(1), json!(0), json!("Complete")]);
    let changes = read(&joined, "players.clock-changes", "1", "2");
    assert_eq!(changes.as_array().unwrap().len(), 2);
    assert_eq!(changes[0][3], 18);
    assert_eq!(changes[1][3], 10);
}

fn read_from(root: &Dir, cache: &str, args: &[&str]) -> Value {
    let output = root.command().env(recorder_forms::local_cache::FORM_CACHE_ENV, root.path.join(cache)).args(args).output().expect("the program starts");
    serde_json::from_slice(&output.stdout).unwrap_or_else(|why| panic!("{args:?} replies with one JSON envelope: {why}\n{}", String::from_utf8_lossy(&output.stderr)))
}

fn damage(path: &std::path::Path, table: replay_data::rows::TableId) {
    use recording_format::{Extent, TableId};
    use std::collections::{BTreeMap, BTreeSet};

    let file = replay::campaign::file::open_reading(path).unwrap();
    let mut parts: BTreeMap<u64, (usize, BTreeSet<TableId>)> = BTreeMap::new();
    for entry in file.runs() {
        let run = file.run_dir(entry.run).unwrap();
        for (index, table) in run.tables.iter().enumerate() {
            let mut hold = |extent: Extent| _ = parts.entry(extent.offset).or_insert_with(|| (extent.stored as usize, BTreeSet::new())).1.insert(table.spec.table);
            table.log_blocks.iter().map(|block| block.extent).chain(table.key_blocks.iter().map(|block| block.extent)).for_each(&mut hold);
            for column in 0..table.columns.len() {
                for hour in run.start.first..=run.through {
                    file.epoch_entry(&run, index, column, hour).unwrap().iter().flat_map(|epoch| &epoch.parts).for_each(|part| hold(part.extent));
                }
            }
        }
    }
    drop(file);
    parts.retain(|_, (_, tables)| tables.iter().eq([&TableId::Recorded(table as u16)]));
    assert!(!parts.is_empty(), "{table:?} has parts of its own");
    let mut bytes = std::fs::read(path).unwrap();
    for (offset, (length, _)) in parts {
        bytes[offset as usize..offset as usize + length].iter_mut().for_each(|byte| *byte ^= 0xff);
    }
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn reloaded_totals_need_evidence_for_each_measurement() {
    use replay_data::rows::{
        AirLossEventRow, AirNavalPatrolHistoryRow, CampaignRow, ClockRow, ConstructionLineOutputRow, CountryLinkRow,
        EQUIPMENT_DESTRUCTION_PARTIAL_REASON, EquipmentDestructionCause, EquipmentDestructionCoverage, EquipmentDestructionRow,
        NavalCombatDetailsRow, NavalCombatParticipantRow, NavalCombatRow, NavalCombatShipRow, ProductionLineOutputRow, Recorded,
        ResourceExchangeRow, RocketProductionOutputRow, ShipRow, SunkConvoyRow, TableId, TableRows, VariantDefinitionRow,
    };
    use replay_frame::frame::TableView;

    let _guard = common::recording_readers();
    let root = state_only("reload-totals");
    let variant = (4_u64 << 32) | 0x46;
    for (matched, carried, extra_ic, sample) in [
        (true, false, 0, None),
        (false, false, 0, None),
        (true, true, 0, None),
        (true, false, 1, None),
        (true, true, 0, Some(8)),
        (true, true, 0, Some(9)),
        (true, true, 1, Some(8)),
    ] {
        let path = root.path.join(format!("rewind-{matched}-{carried}-{extra_ic}-{sample:?}.battleplan"));
        dashboard_base::test_fixtures::fixture_loads_with(&path, b"rewind-totals", &[(0..13, 0), (10..15, 1)], &|hour, frame| {
            let child = frame.complete::<replay_data::rows::tables::CountryFactories>().unwrap()[0].military_total_raw == 600_000;
            let mut countries = frame.complete::<replay_data::rows::tables::Countries>().unwrap().to_vec();
            if !child {
                countries[0].id = 700;
            }
            let mut put = |id: TableId, rows| frame.tables[id.index()] = TableView::Complete(rows).into();
            put(TableId::Countries, TableRows::Countries(countries));
            let production_sample = sample.map(|read| if child { hour } else { hour.min(read) });
            let construction_sample = if child || hour <= 8 { Some(hour) } else { sample.map(|_| 8) };
            put(TableId::Clock, TableRows::Clock(vec![ClockRow {
                hour, unit: Some(hour), production_sample: production_sample.into(), construction_sample: construction_sample.into(), ..Default::default()
            }]));
            let mut history = AirNavalPatrolHistoryRow { country: 701, region: 3, index: 2, ..Default::default() };
            let losses = if hour >= 10 && (!child || matched) { 200_000 } else { 0 };
            history.set_channels(&std::array::from_fn(|channel| if matches!(channel, 3 | 6) { losses } else { 0 }));
            put(TableId::AirNavalPatrolHistories, TableRows::AirNavalPatrolHistories(vec![history]));
            let loss = AirLossEventRow {
                id: 1, game_hour: 10, country: 701, region: 3, daily_slot: 2, family_base: 3, native_cause: 3,
                amount_raw: 200_000, opponent: Some(801), ..Default::default()
            };
            put(TableId::AirLossEvents, TableRows::AirLossEvents((hour == 10 && !child).then_some(loss).into_iter().collect()));
            put(TableId::BuildingBombingDamage, TableRows::BuildingBombingDamage(vec![]));
            put(TableId::SunkShips, TableRows::SunkShips(vec![Default::default()]));
            let retained = if child && !matched { 1 } else { 2 };
            let convoys = SunkConvoyRow {
                owner_country: 801, killer_country: 701,
                convoys: retained + if child && hour >= 11 { 3 } else { 0 },
                ..Default::default()
            };
            put(TableId::SunkConvoys, TableRows::SunkConvoys((hour >= 7).then_some(convoys).into_iter().collect()));
            put(TableId::Provinces, TableRows::Provinces(vec![]));
            put(TableId::LendLeaseEquipment, TableRows::LendLeaseEquipment(vec![]));
            put(TableId::CombatLogEquipment, TableRows::CombatLogEquipment(vec![]));
            put(TableId::Campaign, TableRows::Campaign(vec![CampaignRow { id: b"rewind-totals".to_vec(), start: Some(0).into() }]));
            let destruction = if hour == 0 || child && hour == 10 {
                vec![EquipmentDestructionRow {
                    coverage: EquipmentDestructionCoverage::PartialInterval.into(),
                    unavailable_reason: EQUIPMENT_DESTRUCTION_PARTIAL_REASON.to_owned().into(),
                    ..Default::default()
                }]
            } else if hour == 7 || child && hour == 11 {
                vec![EquipmentDestructionRow {
                    country: if child { 701 } else { 700 }, cause: EquipmentDestructionCause::Attrition,
                    variant, amount_raw: 100_000, ..Default::default()
                }]
            } else {
                Vec::new()
            };
            put(TableId::EquipmentDestruction, TableRows::EquipmentDestruction(destruction));

            let links = [(700, 7), (701, 7), (801, 8)].map(|(id, canonical_slot)| CountryLinkRow { id, canonical_slot });
            put(TableId::CountryLinks, TableRows::CountryLinks(links.to_vec()));
            put(TableId::VariantDefinitions, TableRows::VariantDefinitions(vec![VariantDefinitionRow { id: variant, ..Default::default() }]));
            let since_hour = if child { 10 } else { 0 };
            let units = match (child, hour) {
                (true, _) => i64::from(hour >= 11),
                (false, ..8) => 0,
                (false, 10..) if !matched => 15,
                _ => 9,
            };
            let spent = units + if !child && hour >= 10 { extra_ic } else { 0 };
            let line = ProductionLineOutputRow {
                line: 1, country: if child { 701 } else { 700 }, variant, units, since_hour, exact: true,
                purpose: Recorded::Value(1), spent_raw: Recorded::Value(Some(spent * 100_000)), ..Default::default()
            };
            put(TableId::ProductionLineOutput, TableRows::ProductionLineOutput(vec![line]));
            let rockets = RocketProductionOutputRow { since_hour, exact: true, units_exact: true, ..Default::default() };
            put(TableId::RocketProductionOutput, TableRows::RocketProductionOutput(vec![rockets]));
            let construction = ConstructionLineOutputRow {
                line: 2, country: Some(if child { 701 } else { 700 }).into(), building_type: Some(10).into(), target_state: Some(1).into(),
                since_hour, exact: true, construction_raw: if child { i64::from(hour >= 11) * 100_000 } else { i64::from(hour >= 8) * 500_000 },
                ..Default::default()
            };
            put(TableId::ConstructionLineOutput, TableRows::ConstructionLineOutput(vec![construction]));

            let live = (9..=10).contains(&hour);
            let combat = NavalCombatRow { id: 77, province: 42, ..Default::default() };
            let detail = NavalCombatDetailsRow { combat: 77, province: 42, custom_sea_error: 1, ..Default::default() };
            put(TableId::NavalCombats, TableRows::NavalCombats(live.then_some(combat).into_iter().collect()));
            put(TableId::NavalCombatDetails, TableRows::NavalCombatDetails(live.then_some(detail).into_iter().collect()));
            let mut participants = Vec::new();
            let mut members = Vec::new();
            if live {
                for (side, ship, owner) in [(0, 19, 701), (1, 0, 801)] {
                    participants.push(NavalCombatParticipantRow { combat: 77, ship, owner, side, ..Default::default() });
                    members.push(NavalCombatShipRow { combat: 77, ship, owner, side, ..Default::default() });
                }
            }
            put(TableId::NavalCombatParticipants, TableRows::NavalCombatParticipants(participants));
            put(TableId::NavalCombatShips, TableRows::NavalCombatShips(members));
            put(TableId::NavalResults, TableRows::NavalResults(vec![]));
            put(TableId::NavalResultSources, TableRows::NavalResultSources(vec![]));
            let ship = ShipRow { id: 19, strength: 100_000, sunk_convoys: i32::from(!matched && hour >= 11), ..Default::default() };
            put(TableId::Ships, TableRows::Ships(vec![ship]));

            let deals = [1, 2].map(|resource| ResourceExchangeRow {
                id: u64::from(resource), exporter: 701, importer: 801, resource, delivered: 800_000,
                assigned_factories: i32::from(resource == 1), ..Default::default()
            });
            put(TableId::ResourceExchanges, TableRows::ResourceExchanges(deals.to_vec()));
            put(TableId::CountryProductionModifiers, TableRows::CountryProductionModifiers(vec![]));
            if !carried || child || hour <= 8 {
                frame.metrics.table_ns[TableId::ProductionLineOutput.index()] = 1;
                frame.metrics.table_ns[TableId::RocketProductionOutput.index()] = 1;
            }
            if child || hour <= 8 {
                frame.metrics.table_ns[TableId::ConstructionLineOutput.index()] = 1;
            }
            for table in [TableId::SunkShips, TableId::SunkConvoys, TableId::LendLeaseEquipment, TableId::EquipmentDestruction] {
                frame.metrics.table_ns[table.index()] = 1;
            }
            if child && hour == 10 {
                frame.tables[TableId::AirLossEvents.index()] = TableView::Unavailable { reason: "event ledger first/branch/recovery interval is partial".into() }.into();
                let reason = if matched { "event ledger first/branch/recovery interval is partial" } else { "event ledger lost interval" };
                frame.tables[TableId::BuildingBombingDamage.index()] = TableView::Unavailable { reason: reason.into() }.into();
            }
        });
        let read = |dataset: &str, extra: &[&str]| {
            let mut args = vec!["data", "read", path.to_str().unwrap(), dataset, "--branch", "1", "--limit", "0"];
            args.extend_from_slice(extra);
            ok(&root, &args)
        };
        let air = read("air.losses", &["--hour", "14"]);
        let row = air["readings"][0]["rows"].as_array().unwrap().iter().find(|r| r[0] == "ZZA#7").unwrap();
        if matched {
            assert_eq!(row[5], 2, "{air}");
        } else {
            assert_eq!(row[5]["atLeast"], 0, "{air}");
        }
        let bombing = read("air.bombing-totals", &["--hour", "14"]);
        let country = bombing["readings"][0]["rows"].as_array().unwrap().iter().find(|r| r[0] == "ZZA#7").unwrap();
        if matched {
            assert_eq!(country[5], 0, "{bombing}");
        } else {
            assert_eq!(country[5]["atLeast"], 0, "{bombing}");
        }
        let sunk = read("naval.losses", &["--hour", "14"]);
        let victim = sunk["readings"][0]["rows"].as_array().unwrap().iter().find(|r| r[0] == "ZZB#8").unwrap();
        if matched {
            assert_eq!(victim[5], 5, "{sunk}");
        } else {
            assert_eq!(victim[5]["atLeast"], 5, "{sunk}");
        }
        let naval = read("naval.battles-log", &["--from", "0", "--to", "14"]);
        assert_eq!(naval["count"], 1, "{naval}");
        let battle = &naval["occurrences"][0];
        assert_eq!(battle["born"], 9);
        assert_eq!(battle["cells"][14], "Ended");
        if matched {
            assert_eq!(battle["cells"][12], 0, "{naval}");
        } else {
            assert_eq!(battle["cells"][10]["atLeast"], 0, "{naval}");
        }
        let trade = read("economy.trade-totals", &["--hour", "14"]);
        let pair = &trade["readings"][0]["rows"][0];
        assert_eq!(pair[6]["atLeast"], 0, "{trade}");
        assert_eq!(pair.as_array().unwrap().last().unwrap(), 0, "{trade}");
        let produced = read("production.produced", &["--hour", "14", "--param", "count=units", "--param", "measure=total"]);
        let rows = produced["readings"][0]["rows"].as_array().unwrap();
        let total = rows.iter().find(|r| r[5] == 7 && r[6] == u32::MAX).unwrap();
        let verified_production = matched && (!carried || sample == Some(8)) && extra_ic == 0;
        let losses = read("production.losses", &["--from", "10", "--to", "14"]);
        for (hour, expected) in [(10, 1), (11, 2), (14, 2)] {
            let reading = losses["readings"].as_array().unwrap().iter().find(|r| r["hour"] == hour).unwrap();
            let rows = reading["rows"].as_array().unwrap();
            let country = rows.iter().find(|r| r[0] == "ZZA#7").unwrap();
            let unread = rows.iter().any(|r| r[0] == "ZZA#7/~destruction-unread");
            assert_eq!(unread, !verified_production, "a land loss must not hide missing air coverage: {reading}");
            if verified_production {
                assert_eq!(country[7], expected, "{reading}");
                assert_eq!(country[13], expected, "{reading}");
            } else {
                assert_eq!(country[7]["atLeast"], expected, "{reading}");
                assert!(country[13]["partial"].is_number(), "an incomplete average cost can move either way: {reading}");
            }
        }
        if verified_production {
            assert_eq!(total[4], 10, "{produced}");
        } else {
            assert_eq!(total[4]["atLeast"], 10, "{produced}");
        }
        let spending = read("production.spending", &["--hour", "14", "--param", "scope=military"]);
        let rows = spending["readings"][0]["rows"].as_array().unwrap();
        for key in ["ZZA#7", "ZZA#7/land"] {
            let row = rows.iter().find(|r| r[0] == key).unwrap();
            if verified_production {
                assert_eq!(row[7], 10, "{spending}");
            } else {
                assert_eq!(row[7]["atLeast"], 10, "{spending}");
            }
        }
        let construction = read("production.construction", &["--hour", "14"]);
        let owner = construction["readings"][0]["rows"].as_array().unwrap().iter().find(|r| r[0] == "ZZA#7").unwrap_or_else(|| panic!("{construction}"));
        if sample.is_some() {
            assert_eq!(owner[7], 6, "{construction}");
        } else {
            assert_eq!(owner[7]["atLeast"], 6, "{construction}");
        }
        let score = read("wars.scoreboard", &["--hour", "14"]);
        let country = score["readings"][0]["rows"].as_array().unwrap().iter().find(|r| r[0] == "ZZA#7").unwrap();
        if verified_production {
            assert_eq!(country[9], 10);
        } else {
            assert_eq!(country[9]["atLeast"], 10);
        }
        let models = read("production.produced-models", &["--hour", "14"]);
        let design = format!("M/ZZA#7/d:{variant}");
        let model = models["readings"][0]["rows"].as_array().unwrap().iter().find(|r| r[0] == design).unwrap();
        let entries = game_model::production_detail::decode_design_rows(model[11].as_str().unwrap()).unwrap();
        assert_eq!(entries.iter().map(|entry| entry.units).sum::<i64>(), 10);

        if matched && !carried && extra_ic == 0 {
            let whole = std::fs::read(&path).unwrap();
            let losses = || read_from(&root, "damaged", &["data", "read", path.to_str().unwrap(), "production.losses", "--branch", "1", "--limit", "0", "--hour", "14"]);
            damage(&path, TableId::SunkConvoys);
            let damaged = losses();
            assert!(damaged["ok"] == false && damaged.to_string().contains("SunkConvoys could not be read"), "damage only the check reads is said: {damaged}");
            std::fs::write(&path, whole).unwrap();
            let repaired = losses();
            let country = repaired["result"]["readings"][0]["rows"].as_array().unwrap().iter().find(|row| row[0] == "ZZA#7").unwrap_or_else(|| panic!("{repaired}"));
            assert_eq!(country[7], 2, "and nothing made from it was kept: {repaired}");
        }
    }
}

fn reloaded_power_spending(path: &std::path::Path, end: i32, balance: i64, epoch: u64, log_complete: bool) {
    use replay_data::rows::{
        ClockRow, CountryPowerChangeRow, PoliticsCaptureCoverageRow as Coverage, PowerCause, PowerCurrency, PowerOperation,
        PowerSite, TableId, TableRows, tables,
    };
    use replay_frame::frame::TableView;

    dashboard_base::test_fixtures::fixture_loads_with(path, b"rewind-power", &[(0..end, 0), (10..15, 1)], &|hour, frame| {
        let child = frame.complete::<tables::CountryFactories>().unwrap()[0].military_total_raw == 600_000;
        let first = hour == if child { 10 } else { 0 };
        let mut countries = frame.complete::<tables::Countries>().unwrap().to_vec();
        let (start, payment, cost) = if child { (balance, 11, 3) } else { (105, 7, 5) };
        let paid = if hour >= payment { cost } else { 0 };
        countries[0].political_power_raw = Some((start - paid) * 100_000);
        countries[1].political_power_raw = Some(0);
        let change = CountryPowerChangeRow {
            country: 701, instance: 1, sequence: 1, epoch: if child { epoch } else { 1 }, hour,
            currency: PowerCurrency::Political, operation: PowerOperation::Add, cause: PowerCause::Decision,
            site: PowerSite::AddPoliticalPower, balance_before_raw: start * 100_000,
            requested_delta_raw: Some(-cost * 100_000), realized_delta_raw: (-cost * 100_000).into(),
            ..Default::default()
        };
        let coverage = countries.iter().map(|row| Coverage {
            country: row.id, instance: 1, epoch: if child { epoch } else { 1 },
            since_hour: if first { hour } else { hour - 1 }, through_hour: hour,
            streams: if first { 0 } else { Coverage::ALL_STREAMS },
        }).collect();
        let mut put = |id: TableId, rows| frame.tables[id.index()] = TableView::Complete(rows).into();
        put(TableId::Countries, TableRows::Countries(countries));
        put(TableId::Clock, TableRows::Clock(vec![ClockRow { hour, unit: Some(hour), ..Default::default() }]));
        put(TableId::PoliticsCaptureCoverage, TableRows::PoliticsCaptureCoverage(coverage));
        put(TableId::CountryPowerChanges, TableRows::CountryPowerChanges((hour == payment).then_some(change).into_iter().collect()));
        put(TableId::CountryPowerDaily, TableRows::CountryPowerDaily(vec![]));
        put(TableId::CountryPowerDailyCosts, TableRows::CountryPowerDailyCosts(vec![]));
        if child && first && !log_complete {
            frame.tables[TableId::CountryPowerChanges.index()] = TableView::Unavailable { reason: "politics observation restarted".into() }.into();
        }
    });
}

#[test]
fn power_spending_checks_the_saved_hour_and_the_pause_independently() {
    let _guard = common::recording_readers();
    let root = state_only("reload-power");
    for (end, balance, epoch, log_complete, exact) in [
        (11, 100, 2, true, true),
        (13, 100, 2, true, true),
        (13, 80, 2, true, false),
        (13, 100, 3, true, false),
        (13, 100, 2, false, false),
    ] {
        let path = root.path.join(format!("power-{end}-{balance}-{epoch}-{log_complete}.battleplan"));
        reloaded_power_spending(&path, end, balance, epoch, log_complete);
        let power = ok(&root, &["data", "read", path.to_str().unwrap(), "politics.power-spending", "--branch", "1", "--hour", "14"]);
        let spent = &power["readings"][0]["rows"][0][7];
        if exact {
            assert_eq!(spent, 8, "{power}");
        } else {
            assert_eq!(spent["atLeast"], 8, "{power}");
        }
    }
}

#[test]
fn a_national_focus_costs_its_running_days_and_saved_days_less_what_dropping_one_gives_back() {
    use replay_data::rows::{
        ClockRow, CountryPowerChangeRow as Change, CountryPowerDailyCostRow, CountryPowerDailyRow, FocusRow, PoliticsCaptureCoverageRow as Coverage,
        PowerCause, PowerCurrency, PowerDailyCostKind, PowerIdentity, PowerOperation, PowerOriginKind, PowerSite, TableId, TableRows, tables,
    };
    use replay_frame::frame::TableView;

    const POINT: i64 = 100_000;
    const GROSS: i64 = 4 * POINT;
    const OTHER_COST: i64 = POINT / 2;
    const FOCUS_COST: i64 = 2 * POINT;
    const FIRST: i32 = 5;
    const DROPPED: i32 = 78;
    const SECOND: i32 = 101;
    const END: i32 = 150;
    let focus = |hour: i32| match hour {
        FIRST..=77 => Some("ZZ_first"),
        SECOND.. => Some("ZZ_second"),
        _ => None,
    };
    let cost = |day: i32| OTHER_COST + if focus(day - 1).is_some() { FOCUS_COST } else { 0 };
    let events = |hour: i32| {
        let change = |sequence: i32, cause, operation, amount: i64, token: &str| Change {
            country: 701, instance: 1, sequence: sequence as u64, epoch: 1, hour, currency: PowerCurrency::Political, operation, cause, site: PowerSite::AddPoliticalPower,
            requested_delta_raw: Some(amount), realized_delta_raw: amount.into(),
            identity: PowerIdentity {
                item_key: token.into(), origin_key: token.into(),
                origin_kind: if token.is_empty() { PowerOriginKind::None } else { PowerOriginKind::Focus },
                ..Default::default()
            },
            ..Default::default()
        };
        match hour {
            FIRST => vec![change(hour, PowerCause::Focus, PowerOperation::Add, -3 * POINT, "ZZ_first")],
            DROPPED => vec![change(hour, PowerCause::FocusRefund, PowerOperation::Refund, 7 * POINT, "ZZ_first")],
            SECOND => vec![change(hour, PowerCause::Focus, PowerOperation::Add, -9 * POINT, "ZZ_second")],
            _ if hour > 0 && hour % 24 == 0 => vec![change(hour, PowerCause::DailyGain, PowerOperation::Add, GROSS - cost(hour), "")],
            _ => Vec::new(),
        }
    };
    let balance = |hour: i32| 50 * POINT + (0..=hour).flat_map(events).map(|event| event.requested_delta_raw.unwrap()).sum::<i64>();

    let _guard = common::recording_readers();
    let root = state_only("focus-power");
    let path = root.path.join("focus.battleplan");
    let files = [("common/modifiers/00_static_modifiers.txt", "gain_focus = { political_power_cost = 2 }")];
    dashboard_base::test_fixtures::fixture_loads_with_files(&path, b"focus-power", &[(0..END, 0)], &files, &|hour, frame| {
        let day = hour / 24 * 24;
        let mut countries = frame.complete::<tables::Countries>().unwrap().to_vec();
        countries[0].political_power_raw = Some(balance(hour));
        countries[1].political_power_raw = Some(0);
        let coverage = countries.iter().map(|row| Coverage {
            country: row.id, instance: 1, epoch: 1, since_hour: (hour - 1).max(0), through_hour: hour,
            streams: if hour == 0 { 0 } else { Coverage::ALL_STREAMS },
        }).collect();
        let changes = events(hour).into_iter().map(|event| Change { balance_before_raw: balance(hour - 1), ..event }).collect();
        let daily = (day > 0).then(|| CountryPowerDailyRow {
            country: 701, instance: 1, epoch: 1, day_hour: day, pp_gross_gain_raw: Some(GROSS), pp_cost_raw: Some(cost(day)),
            pp_net_gain_raw: Some(GROSS - cost(day)), pp_realized_delta_raw: Some(GROSS - cost(day)), pp_sequence: Some(day as u64), ..Default::default()
        });
        let costs = (day > 0).then(|| CountryPowerDailyCostRow {
            country: 701, instance: 1, epoch: 1, day_hour: day, pp_sequence: day as u64, component: PowerDailyCostKind::PoliticalPowerCostModifier,
            cost_raw: cost(day), cause: PowerCause::DailyGain, ..Default::default()
        });
        let mut put = |id: TableId, rows| frame.tables[id.index()] = TableView::Complete(rows).into();
        put(TableId::Countries, TableRows::Countries(countries));
        put(TableId::Clock, TableRows::Clock(vec![ClockRow { hour, unit: Some(hour), ..Default::default() }]));
        put(TableId::Focus, TableRows::Focus(vec![FocusRow { country: 701, current: focus(hour).map(Into::into), ..Default::default() }]));
        put(TableId::PoliticsCaptureCoverage, TableRows::PoliticsCaptureCoverage(coverage));
        put(TableId::CountryPowerChanges, TableRows::CountryPowerChanges(changes));
        put(TableId::CountryPowerDaily, TableRows::CountryPowerDaily(daily.into_iter().collect()));
        put(TableId::CountryPowerDailyCosts, TableRows::CountryPowerDailyCosts(costs.into_iter().collect()));
    });
    let spent = |hour: i32| {
        let read = ok(&root, &["data", "read", path.to_str().unwrap(), "politics.power-spending", "--hour", &hour.to_string(), "--columns", "value,gained"]);
        let rows = read["readings"][0]["rows"].as_array().unwrap().clone();
        let value = |name: &str| rows.iter().find(|row| row[1] == name).map(|row| row[2].clone()).unwrap_or(Value::Null);
        let gained = rows.iter().find(|row| row[0].as_str().unwrap().split('/').count() == 1 && !row[3].is_null()).map(|row| row[3].clone()).unwrap();
        (value("National Focus"), value("While Running"), value("Saved Days"), value("Daily Costs"), rows[0][2].clone(), gained)
    };
    assert_eq!(spent(DROPPED - 1), (json!(7), json!(4), json!(3), json!(1), json!(8), json!(8)), "two days at the mod's price beside the other daily cost, and the days saved up before the pick");
    assert_eq!(spent(DROPPED), (json!(0), json!(0), json!(0), json!(1), json!(1), json!(8)), "what the game gives back for a dropped focus is neither spent nor gained");
    assert_eq!(spent(END - 1), (json!(13), json!(4), json!(9), json!(2.5), json!(15.5), json!(20)), "the next focus pays for its own days");
}

#[test]
fn a_reload_is_checked_again_after_packing_and_damage_only_that_check_reads_is_never_taken_for_an_answer() {
    use recorder_forms::recorded::{OpenControl, Refreshed, Views, open_immediate, refresh};
    use replay::campaign::recorded::{Recorded, Threads};
    use std::collections::BTreeSet;
    use std::sync::Arc;

    let _guard = common::recording_readers();
    let root = state_only("reload-damaged");
    let path = root.path.join("power.battleplan");
    reloaded_power_spending(&path, 13, 100, 2, true);
    let wanted: BTreeSet<String> = recorder_forms::cache::groups_for_dataset("politics.power-spending").into_iter().collect();
    let derive = |cache: &str, opened: Option<Arc<Recorded>>| {
        let control = OpenControl { wanted_groups: Some(wanted.clone()), cache_root: Some(root.path.join(cache)), ..OpenControl::default() };
        refresh(&path, Threads::Global, &control, || {}, opened).unwrap()
    };

    let whole = std::fs::read(&path).unwrap();
    let first = replay::campaign::file::open_reading(&path).unwrap().revision();
    damage(&path, replay_data::rows::TableId::PoliticsCaptureCoverage);
    let Refreshed::Kept(Views::NotUpdated(why)) = derive("damaged", None) else { panic!("a check that could not read its table has no answer") };
    assert!(why.contains("PoliticsCaptureCoverage"), "{why}");
    let kept = || recorder_forms::local_cache::cached_groups_on_disk_in(&root.path.join("damaged"), &replay::campaign::file::open_reading(&path).unwrap(), &[]);
    assert!(kept().is_disjoint(&wanted), "and nothing made from it is kept");
    std::fs::write(&path, &whole).unwrap();
    assert!(matches!(derive("damaged", None), Refreshed::Updated { .. }));
    assert!(kept().is_superset(&wanted));

    let opened = Arc::new(open_immediate(&path, Threads::Global, Some(&root.path.join("packed"))).unwrap().recorded);
    let packed = replay::campaign::tighten::tighten(&path, &std::sync::atomic::AtomicBool::new(false)).unwrap();
    assert!(matches!(packed, replay::campaign::tighten::Outcome::Done { .. }), "{packed:?}");
    assert_ne!(replay::campaign::file::open_reading(&path).unwrap().revision(), first, "the open campaign's file was packed again");
    assert!(matches!(derive("packed", Some(opened)), Refreshed::Updated { .. }), "the reload is checked in the packed file");
    let stored = || {
        let forms = common::files_in(&root.path.join("packed")).into_iter().filter(|file| file.extension().is_some_and(|kind| kind == "form"));
        forms.map(|file| (file.metadata().unwrap().modified().unwrap(), file)).collect::<Vec<_>>()
    };
    let made = stored();
    let power = read_from(&root, "packed", &["data", "read", path.to_str().unwrap(), "politics.power-spending", "--branch", "1", "--hour", "14"]);
    assert_eq!(power["result"]["readings"][0]["rows"][0][7], 8, "{power}");
    assert!(!made.is_empty() && stored() == made, "that is what was derived then, not worked out again for the reading");
}

#[test]
fn a_headless_wait_advances_the_clock_once_including_a_fractional_frame() {
    let root = state_only("wait-clock");
    let recording = root.path.join("campaign.battleplan");
    common::cached_fixture_recording(&recording, b"wait-clock", 96);
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--session", "default", "--hour", "10"]);
    ok(&root, &["app", "playback", "--session", "default", "--play", "--hours-per-second", "60", "--no-settle"]);
    let hour = || ok(&root, &["app", "playback", "--session", "default"])["playhead"]["hour"].as_i64().unwrap();
    let before = hour();
    ok(&root, &["app", "wait", "--session", "default", "--seconds", "0.25"]);
    assert_eq!(hour() - before, 15);
}

fn the_committed_schema_is(printed: &Value) {
    let mut printed = printed.clone();
    printed["build"] = json!("");
    let text = format!("{}\n", serde_json::to_string_pretty(&printed).unwrap());
    let committed = common::manifest_dir().with_file_name("app-agent").join(format!("schema-v{}.json", app_agent::SCHEMA_VERSION));
    if std::env::var_os("BATTLEPLAN_BLESS").is_some() {
        std::fs::write(&committed, &text).unwrap_or_else(|e| panic!("the schema file {} could not be written: {e}", committed.display()));
        return;
    }
    let was = std::fs::read_to_string(&committed).unwrap_or_else(|e| panic!("the schema file {} could not be read ({e}); run this test once with BATTLEPLAN_BLESS=1 to write it", committed.display())).replace("\r\n", "\n");
    if was != text {
        let fresh = std::env::temp_dir().join("battleplan-agent-schema.json");
        std::fs::write(&fresh, &text).unwrap_or_else(|e| panic!("the printed schema could not be written to {}: {e}", fresh.display()));
        let line = was.lines().zip(text.lines()).take_while(|(was, now)| was == now).count() + 1;
        panic!("`battleplan-cli schema` no longer prints what {} says; they first differ at line {line}. What it prints now is at {}. If the change is intended, run with BATTLEPLAN_BLESS=1 to replace the file; tools/check-agent-schema.py then decides whether the change only adds.", committed.display(), fresh.display());
    }
}

#[test]
fn every_command_answers_its_help_and_the_schema_lists_it() {
    let root = dir("schema");
    let schema = ok(&root, &["schema"]);
    assert_eq!(schema["schemaVersion"], app_agent::SCHEMA_VERSION);
    the_committed_schema_is(&schema);
    let names: Vec<&str> = schema["commands"].as_array().unwrap().iter().map(|command| command["name"].as_str().unwrap()).collect();
    for wanted in ["data read", "render", "export", "session start", "app click", "record status", "dev record"] {
        assert!(names.contains(&wanted), "{wanted} is in the schema");
    }
    let dev = schema["commands"].as_array().unwrap().iter().find(|command| command["name"] == "dev inspect").unwrap();
    assert_eq!(dev["unstable"], true, "developer tools are marked unstable");
    let one = ok(&root, &["schema", "data", "read"]);
    assert_eq!(one["commands"].as_array().unwrap().len(), 1);
    let help = program().args(["render", "--help"]).output().unwrap();
    assert!(help.status.success(), "help is not an error");
    assert!(String::from_utf8_lossy(&help.stdout).contains("Effect: writes the --out file."));
    let overview = String::from_utf8_lossy(&program().arg("--help").output().unwrap().stdout).into_owned();
    assert!(overview.contains("Developer (unstable"), "the overview lists the developer tools under their own heading");
    let (gone, reply) = cli(&root, &["export-video", "a.battleplan"]);
    assert_eq!((gone.status.code(), reply["error"]["code"].as_str()), (Some(2), Some("command.unknown")), "export-video is refused by name and points at export");
}

#[test]
fn the_mcp_server_offers_one_tool_per_command_and_replies_with_the_cli_envelope() {
    use app_agent::channel;

    let root = state_only("mcp");
    let recording = root.recording();
    let mut child = root.command().args(["mcp", "--groups", "library,data,session,app"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut ask = |id: u64, method: &str, params: Value| -> Value {
        let params = crate::agent_contract::carried(&params);
        writeln!(stdin, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).unwrap();
        loop {
            let line = lines.next().expect("a reply").unwrap();
            let message: Value = serde_json::from_str(&line).unwrap();
            if message["id"] == id {
                return message;
            }
        }
    };
    let found = ask(1, "server/discover", json!({}));
    assert_eq!(found["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"], "battleplan");
    let listed = ask(2, "tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|tool| tool["name"] == "data_read") && !tools.iter().any(|tool| tool["name"].as_str().unwrap().starts_with("dev_")), "developer tools only when asked");
    let read = ask(3, "tools/call", json!({ "name": "data_read", "arguments": { "recording": recording, "dataset": "world.factories", "hour": 30 } }));
    let text: Value = serde_json::from_str(read["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let (_, direct) = cli(&root, &["data", "read", recording.to_str().unwrap(), "world.factories", "--hour", "30"]);
    assert_eq!(text, direct, "a tool call replies with exactly the CLI's envelope");
    let refused = ask(4, "tools/call", json!({ "name": "data_describe", "arguments": { "dataset": "world.factorys" } }));
    assert_eq!(refused["result"]["isError"], true);
    let error: Value = serde_json::from_str(refused["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(error["error"]["code"], "dataset.unknown");

    let profile = root.path.join("source");
    let config = platform::Folders::under(&profile, &profile).config().unwrap();
    std::fs::create_dir_all(&config).unwrap();
    let mut settings = app_state::settings::Settings::default();
    settings.appearance.scheme = app_state::settings::Scheme::Light;
    let mut pages = app_shell::catalogue::build().document();
    pages.pages[0].label = Some("My overview".into());
    let documents = [
        ("settings.json", serde_json::to_vec(&app_state::document::Stored(settings)).unwrap()),
        ("pages.json", serde_json::to_vec(&app_state::document::Stored(pages)).unwrap()),
        ("campaign-notes.json", serde_json::to_vec(&app_state::document::Stored(app_state::session::CampaignNotes::default())).unwrap()),
    ];
    for (name, document) in &documents {
        std::fs::write(config.join(name), document).unwrap();
    }
    let copied = || {
        let data = root.path.join("agent/sessions/shared/data");
        let destination = platform::Folders::under(&data, &data).config().unwrap();
        for (name, document) in &documents {
            let bytes = std::fs::read(destination.join(name)).unwrap_or_else(|error| panic!("{name} missing from session: {error}"));
            assert_eq!(bytes, *document, "{name}");
        }
    };
    let started = ask(5, "tools/call", json!({ "name": "session_start", "arguments": { "id": "shared", "fromProfile": true, "data": profile } }));
    assert_eq!(started["result"]["isError"], false, "{started}");
    copied();
    ok(&root, &["session", "stop", "shared"]);
    let replacement = ok(&root, &["session", "start", "shared", "--from-profile", "--data", profile.to_str().unwrap(), "--idle", &i64::MAX.to_string()]);
    copied();

    let default = ok(&root, &["session", "start"]);
    let folder = PathBuf::from(default["folder"].as_str().unwrap());
    let mut stale = app_agent::sessions::read(&folder).unwrap();
    let mut active = channel::connect(&stale.pipe, std::time::Duration::from_secs(5)).unwrap();
    let wait = json!({ "command": "app wait", "args": { "shown": "Never shown" }, "cancellable": true });
    channel::write_frame(&mut active, &wait).unwrap();
    assert_eq!(channel::read_frame(&mut active).unwrap().unwrap()["cancelCheck"], true);
    let idle_stop = |pid| channel::ask(&stale.pipe, &json!({ "control": "stopIfIdle", "pid": pid }), std::time::Duration::from_secs(5)).unwrap();
    assert_eq!(idle_stop(stale.pid)["stopping"], false, "a request negotiating cancellation has already entered the session");
    channel::write_frame(&mut active, &json!({ "cancelled": false })).unwrap();
    assert_eq!(channel::read_frame(&mut active).unwrap().unwrap()["cancelCheck"], true, "the request is now queued or running");
    stale.build = "older build".into();
    app_agent::sessions::write(&folder, &stale).unwrap();
    let (_, refused) = cli(&root, &["app", "state", "--session", "default"]);
    assert_eq!(refused["error"]["code"], "session.stale", "a different build cannot stop a busy session: {refused}");
    assert_eq!(app_agent::sessions::read(&folder).unwrap(), stale);
    channel::write_frame(&mut active, &json!({ "cancelled": true })).unwrap();
    assert_eq!(channel::read_frame(&mut active).unwrap().unwrap()["error"]["code"], "request.cancelled");
    let drained = channel::ask(&stale.pipe, &json!({ "command": "app state" }), std::time::Duration::from_secs(5)).unwrap();
    assert_eq!(drained["ok"], true);
    assert_eq!(idle_stop(std::process::id())["stopping"], false, "a stop for a previous host must leave the current host running");
    let mut legacy = serde_json::to_value(&stale).unwrap();
    legacy.as_object_mut().unwrap().remove("stopIfIdle");
    std::fs::write(folder.join(app_agent::sessions::RECORD), serde_json::to_vec(&legacy).unwrap()).unwrap();
    let (_, refused) = cli(&root, &["app", "state", "--session", "default"]);
    assert_eq!(refused["error"]["code"], "session.stale", "an old host cannot promise to stop only while idle: {refused}");
    assert_eq!(app_agent::sessions::read(&folder).unwrap().pid, stale.pid);
    app_agent::sessions::write(&folder, &stale).unwrap();
    let restarted = ask(6, "tools/call", json!({ "name": "app_state", "arguments": { "session": "default" } }));
    assert_eq!(restarted["result"]["isError"], false, "{restarted}");
    #[cfg(windows)]
    assert_ne!(app_agent::sessions::read(&folder).unwrap().pipe, stale.pipe, "a client still holds the previous host's pipe");
    drop(active);
    let reply: Value = serde_json::from_str(restarted["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(reply["warnings"][0]["code"], "session.restarted");
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--session", "default"]);
    let shown = ok(&root, &["app", "show", "analytics", "--session", "default"]);
    let widget = shown["page"]["widgets"][0]["n"].as_u64().unwrap().to_string();
    ok(&root, &["app", "widget", &widget, "--session", "default", "--title", "Custom title"]);
    let reset = ask(7, "tools/call", json!({ "name": "app_widget", "arguments": { "session": "default", "widget": widget, "noTitle": true, "noSettle": true } }));
    let reset: Value = serde_json::from_str(reset["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(reset["ok"], true, "{reset}");
    assert_eq!(reset["result"]["settled"], false);
    assert_ne!(reset["result"]["title"], "Custom title");
    drop(stdin);
    assert!(child.wait().unwrap().success(), "closing stdin ends the server");
    let remaining = ok(&root, &["session", "list"]);
    assert_eq!(remaining["sessions"].as_array().unwrap().len(), 1, "the server stops the default it restarted");
    assert_eq!(remaining["sessions"][0]["state"], "running");
    assert_eq!(remaining["sessions"][0]["pid"], replacement["pid"], "the replacement belongs to another client");
}

#[test]
fn kept_session_output_survives_reuse_until_explicit_cleanup() {
    let root = dir("keep");
    let started = ok(&root, &["session", "start", "default", "--keep"]);
    let folder = PathBuf::from(started["folder"].as_str().unwrap());
    let shot = || {
        let result = ok(&root, &["app", "shot", "--session", "default", "--max-edge", "240"]);
        PathBuf::from(result["path"].as_str().unwrap())
    };
    let first = shot();
    let original = std::fs::read(&first).unwrap();
    let stopped = ok(&root, &["session", "stop", "default", "--keep"]);
    assert_eq!(stopped["kept"], json!([folder]));
    let log = folder.join(app_agent::sessions::LOG);
    std::fs::write(&log, b"retained log").unwrap();
    let collision = folder.join("run-1");
    std::fs::create_dir(&collision).unwrap();
    std::fs::write(collision.join("host.log"), b"existing output").unwrap();

    ok(&root, &["app", "state", "--session", "default"]);
    assert_eq!(std::fs::read(&first).unwrap(), original);
    assert_eq!(std::fs::read(&log).unwrap(), b"retained log");
    let second = shot();
    assert_ne!(first, second);
    assert!(!second.starts_with(&collision));
    ok(&root, &["session", "stop", "default"]);
    assert_eq!(std::fs::read(&first).unwrap(), original);
    assert_eq!(std::fs::read(collision.join("host.log")).unwrap(), b"existing output");
    assert!(!second.exists());
    assert_eq!(ok(&root, &["session", "list"])["sessions"][0]["log"], json!(log));
    let cleaned = ok(&root, &["session", "stop", "default"]);
    assert_eq!(cleaned["cleaned"], json!(["default"]));
    assert!(!folder.exists());

    ok(&root, &["session", "start", "default"]);
    let saved = shot();
    for _ in 0..2 {
        let setup = ok(&root, &["session", "stop", "--all", "--keep"]);
        assert_eq!(setup["kept"], json!([folder]));
        assert_eq!(setup["cleaned"], json!([]));
    }
    let replacement = ok(&root, &["session", "start", "default", "--keep"]);
    let next = shot();
    assert!(next.starts_with(replacement["out"].as_str().unwrap()));
    assert_ne!(next, saved);
    let mut stale = app_agent::sessions::read(&folder).unwrap();
    stale.build = "older build".into();
    app_agent::sessions::write(&folder, &stale).unwrap();
    let (_, restarted) = cli(&root, &["app", "state", "--session", "default"]);
    assert_eq!(restarted["warnings"][0]["code"], "session.restarted");
    ok(&root, &["session", "stop", "default"]);
    assert!(saved.is_file() && next.is_file());
    let listed = ok(&root, &["session", "list"]);
    assert_eq!(listed["sessions"][0]["pid"], replacement["pid"]);
    assert_eq!(listed["sessions"][0]["log"], json!(next.parent().unwrap().parent().unwrap().join(app_agent::sessions::LOG)));
}

#[test]
fn a_headless_session_opens_seeks_lists_and_shoots_and_cleans_up_after_itself() {
    let root = dir("session");
    let recording = root.recording();
    let recording = recording.to_str().unwrap().to_owned();
    let started = ok(&root, &["session", "start", "test-1", "--size", "960x600", "--idle", "5"]);
    let folder = PathBuf::from(started["folder"].as_str().unwrap());
    assert!(folder.starts_with(root.path.join("agent")), "the session lives in the agent folder only");
    let opened = ok(&root, &["app", "open", &recording, "--session", "test-1", "--hour", "30"]);
    assert_eq!(opened["playhead"]["hour"], 30);
    let sought = ok(&root, &["app", "playback", "--seek", "20", "--session", "test-1", "--state"]);
    assert_eq!(sought["playhead"]["hour"], 20);
    assert_eq!(sought["state"]["kind"], "headless");
    ok(&root, &["app", "show", "analytics", "--session", "test-1"]);
    let all = ok(&root, &["app", "ui", "--session", "test-1", "--all", "--limit", "0"]);
    assert!(all["nodes"].as_array().unwrap().iter().any(|node| node["name"] == "World Tension"));
    let (_, offscreen) = cli(&root, &["app", "wait", "--shown", "World Tension", "--timeout", "0", "--session", "test-1"]);
    assert_eq!(offscreen["error"]["code"], "timeout", "{offscreen}");
    ok(&root, &["app", "wait", "--shown", "Scoreboard", "--timeout", "0", "--session", "test-1"]);
    let ui = ok(&root, &["app", "ui", "--session", "test-1", "--limit", "500"]);
    assert!(ui["nodes"].as_array().unwrap().iter().all(|node| node["ref"].as_str().is_some_and(|r| r.starts_with('e'))));
    let shot = ok(&root, &["app", "shot", "--session", "test-1", "--max-edge", "480"]);
    let path = PathBuf::from(shot["path"].as_str().unwrap());
    assert!(path.starts_with(&folder) && path.is_file(), "a screenshot lands in the session's own folder");
    assert!(shot["size"][0].as_u64().unwrap() <= 480);
    let score_box = |nodes: &Value| {
        nodes["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|node| node["name"] == "Scoreboard")
            .and_then(|node| node["box"].as_array())
            .map(|b| (b[2].as_f64().unwrap(), b[1].as_f64().unwrap(), b[3].as_f64().unwrap()))
            .expect("Scoreboard bounds")
    };
    let (sx1, sy0, sy1) = score_box(&ui);
    let gap_at = format!("at:{:.1},{:.1}", sx1 + 4.0, sy0 + 8.0);
    ok(&root, &["app", "scroll", &gap_at, "--by", "-6", "--session", "test-1"]);
    let scrolled_ui = ok(&root, &["app", "ui", "--session", "test-1", "--all", "--limit", "0"]);
    let after_y1 = score_box(&scrolled_ui).2;
    assert!(after_y1 < sy1 - 100.0, "app scroll settles smooth page scroll before returning: before_y1={sy1} after_y1={after_y1} at={gap_at}");
    let (unknown, refused) = cli(&root, &["app", "state", "--session", "tset-1"]);
    assert_eq!((unknown.status.code(), refused["error"]["code"].as_str()), (Some(4), Some("session.unknown")), "a typo starts nothing");
    for option in [["--limit", "0"], ["--format", "csv"]] {
        let (unknown, refused) = cli(&root, &["data", "read", &recording, "world.factories", "--hour", "30", "--session", "tset-1", option[0], option[1]]);
        assert_eq!((unknown.status.code(), refused["error"]["code"].as_str()), (Some(4), Some("session.unknown")), "unbounded reads use the requested session");
    }
    let (_, refused) = cli(&root, &["data", "read", &recording, "world.factories", "--hour", "30", "--session", "window", "--data", root.path.to_str().unwrap()]);
    assert_eq!(refused["error"]["code"], "window.notOpen");
    let (_, read) = cli(&root, &["data", "read", &recording, "world.factories", "--hour", "30", "--session", "test-1", "--limit", "0"]);
    assert_eq!(read["session"], "test-1");
    assert_eq!(read["ok"], true);
    let listed = ok(&root, &["session", "list"]);
    assert!(listed["sessions"].as_array().unwrap().iter().any(|session| session["id"] == "test-1" && session["state"] == "running"));
    assert!(listed["sessions"].as_array().unwrap().iter().all(|session| session["id"] != "tset-1"));
    let stopped = ok(&root, &["session", "stop", "test-1"]);
    assert_eq!(stopped["stopped"], json!(["test-1"]));
    assert!(!folder.exists(), "a stopped session removes its folder");
}

#[test]
fn widget_requests_stay_on_their_named_page() {
    let root = state_only("widget-target");
    let recording = root.recording();
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--session", "default"]);
    ok(&root, &["app", "show", "analytics", "--session", "default"]);
    let page = || ok(&root, &["app", "state", "--fields", "page", "--session", "default"])["page"].clone();
    let before = page();
    let first = &before["widgets"][0];
    let number = first["n"].as_u64().unwrap();
    let typo = format!("nonexistent/{number}");
    let (_, refused) = cli(&root, &["app", "widget", &typo, "--title", "Wrong page", "--session", "default"]);
    assert_eq!(refused["error"]["code"], "widget.unknown", "{refused}");
    assert_eq!(page()["widgets"][0]["title"], first["title"]);
    for args in [
        &["app", "widget", "economy/999999", "--session", "default"][..],
        &["app", "shot", "--widget", "economy/999999", "--session", "default"],
    ] {
        let (_, refused) = cli(&root, args);
        assert_eq!(refused["error"]["code"], "widget.unknown", "{refused}");
        assert_eq!(page()["id"], before["id"]);
    }
    let qualified = format!("{}/{number}", before["id"].as_str().unwrap());
    ok(&root, &["app", "show", "page:economy", "--session", "default"]);
    let edited = ok(&root, &["app", "widget", &qualified, "--title", "Right page", "--session", "default"]);
    assert_eq!(edited["page"], before["id"]);
    assert_eq!(edited["title"], "Right page");
    ok(&root, &["app", "playback", "--seek", "3", "--play", "--hours-per-second", "30", "--timeout", "0", "--session", "default"]);
    let hour = || ok(&root, &["app", "playback", "--session", "default"])["playhead"]["hour"].clone();
    let playing = hour();
    assert_eq!(playing, 3);
    ok(&root, &["app", "map", "--session", "default"]);
    assert_eq!(hour(), playing, "querying the camera must not run the clock");
}

#[test]
fn compact_state_tracks_detail_windows_as_they_open_stack_and_close() {
    let root = state_only("detail-stack");
    let recording = root.path.join("campaign.battleplan");
    dashboard_base::test_fixtures::fixture_faction_recording(&recording, b"detail-stack", 48, 30);
    ok(&root, &["session", "start", "details", "--size", "1920x1080"]);
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--hour", "20", "--session", "details"]);
    ok(&root, &["app", "show", "page:diplomacy", "--session", "details"]);
    let state = || ok(&root, &["app", "state", "--fields", "details", "--session", "details"]);
    let open = |faction: &str| {
        ok(&root, &["app", "click", faction, "--within", "Factions", "--role", "list-item", "--session", "details"]);
    };
    assert_eq!(state(), json!({ "details": [] }));
    open("Bexmark Compact");
    let first = state();
    let a = &first["details"][0];
    assert_eq!(a["subject"], "faction#2");
    assert_eq!(a["title"], "Faction");
    open("Zenith Accord");
    let stacked = state();
    assert_eq!(stacked["details"].as_array().unwrap().len(), 2);
    assert_eq!(&stacked["details"][0], a);
    assert_ne!(stacked["details"][1]["id"], a["id"]);
    assert_eq!(stacked["details"][1]["subject"], "faction#1");
    ok(&root, &["app", "key", "Escape", "--session", "details"]);
    assert_eq!(state(), first, "Escape closes the top detail and leaves the earlier one open");
}

#[test]
fn only_a_published_ui_listing_refreshes_stale_refs() {
    let root = dir("stale-ref");
    ok(&root, &["app", "show", "analytics", "--session", "default"]);
    let ui = ok(&root, &["app", "ui", "--session", "default"]);
    let target = format!("ref:{}", ui["nodes"][0]["ref"].as_str().unwrap());
    let shown = ok(&root, &["app", "show", "settings", "--session", "default", "--state"]);
    assert_eq!(shown["location"], "settings");
    assert_eq!(shown["state"]["settingsSection"], "folders");
    assert_eq!(shown["state"]["page"], Value::Null);
    ok(&root, &["app", "wait", "--gone", "not-present", "--session", "default"]);
    for _ in 0..2 {
        let (_, refused) = cli(&root, &["app", "shot", "--target", &target, "--session", "default"]);
        assert_eq!(refused["error"]["code"], "ui.stale", "{refused}");
    }
    let fresh = ok(&root, &["app", "ui", "--session", "default"]);
    assert_ne!(fresh["generation"], ui["generation"]);
    let (_, refused) = cli(&root, &["app", "shot", "--target", &target, "--session", "default"]);
    assert_eq!(refused["error"]["code"], "ui.stale", "{refused}");
    let target = format!("ref:{}", fresh["nodes"][0]["ref"].as_str().unwrap());
    ok(&root, &["app", "shot", "--target", &target, "--session", "default"]);
    ok(&root, &["app", "show", "settings:key-bindings", "--session", "default"]);
    let keys_ui = ok(&root, &["app", "ui", "--session", "default", "--limit", "0"]);
    let first_row = keys_ui["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["name"].as_str().is_some_and(|name| name.starts_with("Change ")))
        .expect("a Change binding button inside key-bindings settings body");
    let row_name = first_row["name"].as_str().unwrap().to_owned();
    let row_y = first_row["box"][1].as_f64().unwrap();
    let scroll_at = format!("at:{:.1},{:.1}", (first_row["box"][0].as_f64().unwrap() + first_row["box"][2].as_f64().unwrap()) * 0.5, row_y + 10.0);
    let scrolled = ok(&root, &["app", "scroll", &scroll_at, "--by", "-6", "--session", "default"]);
    assert_eq!(scrolled["pictured"], true, "scrolling settings without a campaign settles cleanly: {scrolled}");
    let after_ui = ok(&root, &["app", "ui", "--session", "default", "--all", "--limit", "0"]);
    let after_y = after_ui["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["name"] == row_name)
        .and_then(|node| node["box"][1].as_f64())
        .expect("scrolled Change binding button");
    assert!(after_y < row_y - 20.0, "settings key-bindings body scrolled and settled: before={row_y} after={after_y} at={scroll_at} row={row_name}");
}

#[test]
fn scrolling_past_the_end_of_the_ui_leaves_the_session_usable() {
    let root = state_only("ui-cursor");
    let cursor = format!("r{}", usize::MAX);
    let ui = ok(&root, &["app", "ui", "--after", &cursor, "--session", "default"]);
    assert_eq!(ui["nodes"], json!([]));
    assert_eq!(ui["truncated"], false);
}

#[cfg(target_os = "linux")]
#[test]
fn a_session_takes_its_name_while_the_one_that_had_it_is_still_ending() {
    use app_agent::channel::{Listener, connect, read_frame, write_frame};

    let root = state_only("name-again");
    let name = app_agent::sessions::pipe_name(&root.path.join("agent"), "again").unwrap();
    let _ending = Listener::bind(&name).unwrap();
    let mut next = Listener::bind(&name).expect("a session that has given up its lock no longer keeps its name");
    let mut client = connect(&name, std::time::Duration::ZERO).unwrap();
    write_frame(&mut client, &json!({ "control": "ping" })).unwrap();
    assert_eq!(read_frame(&mut next.accept().unwrap()).unwrap(), Some(json!({ "control": "ping" })), "who asks for the name reaches the new session");
    std::fs::remove_file(&name).unwrap();
}

#[test]
fn scaled_dashboard_targets_and_crops_match_the_visible_widget() {
    let root = dir("scaled-dashboard");
    let recording = root.path.join("campaign.battleplan");
    dashboard_base::test_fixtures::fixture_faction_recording(&recording, b"scaled-dashboard", 48, 30);
    let profile = root.path.join("profile");
    let config = platform::Folders::under(&profile, &profile).config().unwrap();
    std::fs::create_dir_all(&config).unwrap();
    let catalogue = app_shell::catalogue::build();
    let mut pages = catalogue.document();
    let factions = app_state::layout::ViewRef { kind: "factions".into(), view: "default".into() };
    let cell = app_state::layout::Cell { x: app_state::layout::Share::ZERO, y: 0, w: app_state::layout::Share::new(1, 2), h: 10 };
    pages.pages[0].layouts[0].placements = vec![catalogue.placement(&factions, app_state::layout::PlacementId(1), Some(cell)).unwrap()];
    std::fs::write(config.join("pages.json"), serde_json::to_vec(&app_state::document::Stored(pages)).unwrap()).unwrap();
    for (scale, zoom, size, pixels_per_point) in [("1.25", 100, "1440x810", 1.125), ("2", 125, "2880x1620", 2.25)] {
        let mut settings = app_state::settings::Settings::default();
        settings.map.interface_scale = zoom;
        std::fs::write(config.join("settings.json"), serde_json::to_vec(&app_state::document::Stored(settings)).unwrap()).unwrap();
        ok(&root, &["session", "start", "scaled", "--size", size, "--scale", scale, "--from-profile", "--data", profile.to_str().unwrap()]);
        ok(&root, &["app", "open", recording.to_str().unwrap(), "--hour", "20", "--session", "scaled"]);
        ok(&root, &["app", "show", "page:overview", "--session", "scaled"]);
        let shot = ok(&root, &["app", "shot", "--widget", "Factions", "--session", "scaled"]);
        let ui = ok(&root, &["app", "ui", "--role", "group", "--limit", "0", "--session", "scaled"]);
        assert_eq!(ui["size"], json!([1280.0, 720.0]));
        let nodes = ui["nodes"].as_array().unwrap();
        let widget = nodes.iter().find(|node| node["name"] == "Factions").unwrap();
        let pictured = |shot: &Value, node: &Value| {
            let edge = |at: usize| (node["box"][at].as_f64().unwrap() * pixels_per_point).round();
            for (side, whole) in [edge(2) - edge(0), edge(3) - edge(1)].into_iter().enumerate() {
                let size = shot["size"][side].as_f64().unwrap();
                assert!((size - whole).abs() <= 1.0, "a box written to a tenth of a point is at most a pixel off: {} and {node}", shot["size"]);
            }
        };
        pictured(&shot, widget);
        let country = || {
            let ui = ok(&root, &["app", "ui", "--within", "Factions", "--role", "list-item", "--limit", "0", "--all", "--session", "scaled"]);
            let rows: Vec<_> = ui["nodes"].as_array().unwrap().iter().filter(|node| node["name"] == "Zedland").collect();
            assert_eq!(rows.len(), 1, "{rows:?}");
            rows[0].clone()
        };
        let target = |row: &Value| format!("ref:{}", row["ref"].as_str().unwrap());
        let before = country();
        let row = ok(&root, &["app", "shot", "--target", &target(&before), "--session", "scaled"]);
        pictured(&row, &before);
        let after = country();
        assert_eq!(after["box"], before["box"]);
        let clicked = ok(&root, &["app", "click", &target(&after), "--state", "--session", "scaled"]);
        assert_eq!(clicked["state"]["details"][0]["subject"], "faction#1", "{clicked}");
        let header = ok(&root, &["app", "ui", "--match", "Header Country:", "--session", "scaled"]);
        assert_eq!(header["nodes"][0]["value"], app_shell::header::CHOOSE_COUNTRY, "{header}");
        ok(&root, &["session", "stop", "scaled"]);
    }
}

#[test]
fn a_quickly_packed_picture_of_a_patterned_ground_stays_small_and_keeps_every_pixel() {
    let (width, height, mut noise) = (640_u32, 360_u32, 1_u32);
    let ground = (0..width * height).flat_map(|_| {
        noise ^= noise << 13;
        noise ^= noise >> 17;
        noise ^= noise << 5;
        let step = (noise >> 7 & 1) as u8;
        [8 + step, 9 + step, 12 + step, 255]
    });
    let shot = app_capture::Shot { width, height, rgba: ground.collect() };
    let mut packed = Vec::new();
    shot.png_fast_into(&mut packed).unwrap();
    assert!(packed.len() * 3 < shot.rgba.len(), "{} of {} bytes: the filter is on", packed.len(), shot.rgba.len());
    let root = state_only("packed");
    let path = root.path.join("ground.png");
    std::fs::write(&path, &packed).unwrap();
    assert!(app_capture::Shot::read_png(&path).unwrap() == shot, "every pixel comes back");
}

#[test]
fn invalid_shot_regions_are_refused_before_resizing_the_image() {
    let root = dir("crop-edges");
    ok(&root, &["session", "start", "--size", "960x600", "--scale", &common::one_pixel_per_point()]);
    for region in ["2000,0,10,500", "0,900,500,10", "NaN,0,50,50", "0,0,inf,20", "1,2,bad,3,4", "-55,0,10,10"] {
        let (_, refused) = cli(&root, &["app", "shot", "--region", region, "--max-edge", "128", "--session", "default"]);
        assert_eq!(refused["error"]["code"], "region.invalid", "{region}: {refused}");
    }
    let clipped = ok(&root, &["app", "shot", "--region", "930,550,100,100", "--session", "default"]);
    assert_eq!(clipped["size"], json!([30, 50]));
    let clipped = PathBuf::from(clipped["path"].as_str().unwrap());
    assert_eq!(app_capture::Shot::read_png(&clipped).map(|shot| [shot.width, shot.height]).unwrap(), [30, 50]);
    let number: u32 = clipped.file_stem().and_then(|stem| stem.to_str()).and_then(|stem| stem.strip_prefix("shot-")).unwrap().parse().unwrap();
    let taken = clipped.with_file_name(format!("shot-{:04}.png", number + 1));
    std::fs::create_dir(&taken).unwrap();
    let (_, refused) = cli(&root, &["app", "shot", "--session", "default"]);
    assert_eq!(refused["error"]["code"], "write.failed", "{refused}");
    assert!(refused["error"]["message"].as_str().is_some_and(|why| why.contains(taken.file_name().unwrap().to_str().unwrap())), "the file is named: {refused}");
    assert_eq!(common::files_in(clipped.parent().unwrap()).into_iter().filter(|file| file.extension().is_none_or(|kind| kind != "png")).collect::<Vec<_>>(), Vec::<PathBuf>::new(), "nothing half written is left");
    let (_, refused) = cli(&root, &["app", "shot", "--target", "map:100,100", "--session", "default"]);
    assert_eq!(refused["error"]["code"], "region.invalid", "{refused}");

    let recording = root.recording();
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--session", "default", "--hour", "20"]);
    ok(&root, &["app", "show", "map", "--session", "default"]);
    ok(&root, &["app", "click", "Pop Out Map", "--session", "default"]);
    ok(&root, &["app", "show", "analytics", "--session", "default"]);
    let region = ok(&root, &["app", "shot", "--popout", "--region", "0,0,100,100", "--session", "default"]);
    assert_eq!(region["size"], json!([100, 100]));
    let ui = ok(&root, &["app", "ui", "--match", "Scoreboard", "--session", "default"]);
    let target = format!("ref:{}", ui["nodes"][0]["ref"].as_str().unwrap());
    for (flag, value) in [("--target", target.as_str()), ("--widget", "overview/1")] {
        let (_, refused) = cli(&root, &["app", "shot", "--popout", flag, value, "--session", "default"]);
        assert_eq!(refused["error"]["code"], "region.invalid", "{refused}");
    }
}

fn profile(root: &Dir, name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let data = root.path.join(name);
    let folders = platform::Folders::under(&data, &data);
    let config = folders.config().unwrap();
    let user = root.path.join(format!("{name}-user"));
    let game = root.path.join(format!("{name}-game"));
    std::fs::create_dir_all(&config).unwrap();
    std::fs::create_dir_all(&user).unwrap();
    std::fs::create_dir_all(&game).unwrap();
    let mut settings = app_state::settings::Settings::default();
    settings.folders.game = Some(game.clone());
    std::fs::write(config.join("settings.json"), serde_json::to_vec(&app_state::document::Stored(settings)).unwrap()).unwrap();
    let shared = replay_settings::shared_folders::SharedFolders { user: Some(user.clone()), ..Default::default() };
    std::fs::write(folders.data().unwrap().join(replay_settings::shared_folders::FILE), serde_json::to_vec(&shared).unwrap()).unwrap();
    (data, user, game)
}

#[test]
fn a_data_export_protects_both_the_session_and_the_callers_folders() {
    let root = state_only("session-export-folders");
    let recording = root.recording();
    let (source, session_user, session_game) = profile(&root, "source");
    let (caller, caller_user, caller_game) = profile(&root, "caller");
    ok(&root, &["session", "start", "guarded", "--data", source.to_str().unwrap(), "--from-profile"]);
    let export = |path: &std::path::Path| cli(&root, &[
        "data", "export", recording.to_str().unwrap(), "world.factories", "--hour", "20", "--out", path.to_str().unwrap(),
        "--session", "guarded", "--data", caller.to_str().unwrap(), "--overwrite",
    ]).1;
    for protected in [session_game, caller_game, session_user, caller_user] {
        let dest = protected.join("prior.csv");
        std::fs::write(&dest, b"prior contents").unwrap();
        let reply = export(&dest);
        assert_eq!(reply["error"]["code"], "path.protected", "{reply}");
        assert_eq!(std::fs::read(&dest).unwrap(), b"prior contents");
        assert_eq!(std::fs::read_dir(protected).unwrap().count(), 1);
    }
    assert_eq!(export(&root.path.join("allowed.csv"))["ok"], true);
}

#[test]
fn analytics_refresh_respects_the_session_and_callers_folders_and_reports_only_actual_replacements() {
    let root = state_only("refresh-folders");
    let recording = root.path.join("stale.battleplan");
    let campaign = format!("refresh-folders-{}", std::process::id());
    common::cached_fixture_recording(&recording, campaign.as_bytes(), 4);
    let dataset = String::from("wars.casualty-totals");
    assert!(
        recorder_forms::decl::written_of(&dataset).is_some() && app_shell::details::reading::registered(&dataset).is_some(),
        "{dataset} is a registered dataset the recorder writes a form of"
    );
    let stale = std::fs::read(&recording).unwrap();

    let (caller, _, game) = profile(&root, "caller");
    let (session, user, _) = profile(&root, "session");
    let caller_cache = dashboard_core::config::Config::content_cache_dir_in(&platform::Folders::under(&caller, &caller)).unwrap().join("form-cache");
    let session_cache = dashboard_core::config::Config::content_cache_dir_in(&platform::Folders::under(&session, &session)).unwrap().join("form-cache");
    let clear_caches = || {
        let _ = std::fs::remove_dir_all(&caller_cache);
        let _ = std::fs::remove_dir_all(&session_cache);
    };
    ok(&root, &["session", "start", "guarded", "--data", session.to_str().unwrap(), "--from-profile"]);
    let read = |path: &std::path::Path, extra: &[&str]| {
        let mut args = vec!["data", "read", path.to_str().unwrap(), &dataset, "--hour", "0", "--data", caller.to_str().unwrap()];
        args.extend_from_slice(extra);
        let reply = cli(&root, &args).1;
        assert_eq!(reply["ok"], true, "{reply}");
        reply
    };
    for protected in [&game, &user] {
        clear_caches();
        let path = protected.join("stale.battleplan");
        std::fs::write(&path, &stale).unwrap();
        let reply = read(&path, &["--session", "guarded"]);
        assert!(std::fs::read(&path).unwrap() == stale, "{} was replaced", path.display());
        assert!(reply.get("warnings").is_none(), "{reply}");
        assert_eq!(std::fs::read_dir(protected).unwrap().count(), 1);
    }
    let csv = root.path.join("results.csv");
    let export = |path: &std::path::Path| cli(&root, &[
        "data", "export", path.to_str().unwrap(), &dataset, "--hour", "0", "--data", caller.to_str().unwrap(),
        "--session", "guarded", "--out", csv.to_str().unwrap(), "--overwrite",
    ]).1;
    clear_caches();
    let guarded = user.join("stale.battleplan");
    let reply = export(&guarded);
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(reply.get("warnings").is_none(), "{reply}");
    assert!(std::fs::read(&guarded).unwrap() == stale);
    clear_caches();
    let exported = root.path.join("export.battleplan");
    std::fs::write(&exported, &stale).unwrap();
    let reply = export(&exported);
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(std::fs::read(&exported).unwrap() == stale, "local cache must never modify the recording");
    assert!(reply.get("warnings").is_none(), "{reply}");
    let failed_read = |flags: &[&str]| {
        clear_caches();
        std::fs::write(&recording, &stale).unwrap();
        let mut args = vec!["data", "read", recording.to_str().unwrap(), &dataset, "--data", caller.to_str().unwrap()];
        args.extend_from_slice(flags);
        let reply = cli(&root, &args).1;
        assert_eq!(reply["ok"], false, "{reply}");
        reply
    };
    for flags in [&[][..], &["--format", "csv"], &["--limit", "0"], &["--session", "guarded"]] {
        let mut args = vec!["--hour", "0", "--columns", "no-such-column"];
        args.extend_from_slice(flags);
        let reply = failed_read(&args);
        assert_eq!(reply["error"]["code"], "column.unknown", "{reply}");
        assert!(std::fs::read(&recording).unwrap() == stale);
        assert!(reply.get("warnings").is_none(), "{reply}");
        assert!(read(&recording, flags).get("warnings").is_none());
    }
    for (flags, code) in [
        (&["--hour", "4"][..], "hour.outside"),
        (&["--hour", "0", "--branch", "42"], "branch.unknown"),
        (&["--hour", "0", "--join", "42:41"], "join.invalid"),
    ] {
        let reply = failed_read(flags);
        assert_eq!(reply["error"]["code"], code, "{reply}");
        assert!(std::fs::read(&recording).unwrap() == stale, "{flags:?} replaced the recording");
        assert!(reply.get("warnings").is_none(), "{reply}");
    }
    for flags in [&[][..], &["--format", "csv"], &["--session", "guarded"]] {
        clear_caches();
        std::fs::write(&recording, &stale).unwrap();
        let reply = read(&recording, flags);
        assert!(std::fs::read(&recording).unwrap() == stale);
        assert!(reply.get("warnings").is_none(), "{reply}");
        assert!(read(&recording, flags).get("warnings").is_none());
    }
    let protected = game.join("stale.battleplan");
    clear_caches();
    assert!(read(&protected, &[]).get("warnings").is_none());
    assert!(std::fs::read(&protected).unwrap() == stale, "a direct read replaced the caller's protected recording");
    ok(&root, &["app", "open", protected.to_str().unwrap(), "--data", caller.to_str().unwrap(), "--session", "guarded"]);
    let rendered = root.path.join("overview.png");
    let render = |path: &std::path::Path, target: &str| cli(&root, &[
        "render", path.to_str().unwrap(), "--target", target, "--hour", "0", "--size", "640x360",
        "--out", rendered.to_str().unwrap(), "--data", caller.to_str().unwrap(), "--overwrite",
    ]).1;
    clear_caches();
    let reply = render(&protected, "page:overview");
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(reply.get("warnings").is_none(), "{reply}");
    assert!(std::fs::read(&protected).unwrap() == stale, "the headless desktop or renderer replaced the caller's protected recording");
    clear_caches();
    let writable = root.path.join("render.battleplan");
    std::fs::write(&writable, &stale).unwrap();
    let reply = render(&writable, "page:missing");
    assert_eq!(reply["ok"], false, "{reply}");
    assert!(std::fs::read(&writable).unwrap() == stale);
    assert!(reply.get("warnings").is_none(), "{reply}");
    clear_caches();
    let reply = render(&writable, "page:overview");
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(std::fs::read(&writable).unwrap() == stale);
    assert!(reply.get("warnings").is_none(), "{reply}");
    clear_caches();
}

#[test]
fn a_session_render_uses_its_own_pages_even_with_a_different_caller_profile() {
    let root = state_only("session-render");
    let recording = root.recording();
    let caller = root.path.join("caller");
    let config = platform::Folders::under(&caller, &caller).config().unwrap();
    std::fs::create_dir_all(&config).unwrap();
    let mut pages = app_shell::catalogue::build().document();
    pages.pages.retain(|page| page.id == pages.shown);
    pages.shown = app_state::layout::PageId("caller".into());
    pages.pages[0].id = pages.shown.clone();
    std::fs::write(config.join("pages.json"), serde_json::to_vec(&app_state::document::Stored(pages)).unwrap()).unwrap();
    let out = root.path.join("overview.png");
    let args = ["render", recording.to_str().unwrap(), "--target", "page:overview", "--hour", "20", "--size", "640x360", "--out", out.to_str().unwrap(), "--data", caller.to_str().unwrap()];
    let (_, direct) = cli(&root, &args);
    assert!(direct["error"]["message"].as_str().unwrap().contains(app_shell::export::NO_PAGE), "{direct}");
    ok(&root, &["session", "start", "render-profile", "--size", "960x600"]);
    let mut session = args.to_vec();
    session.extend(["--session", "render-profile"]);
    let rendered = ok(&root, &session);
    assert_eq!(rendered["target"], "page:overview");
    assert!(out.is_file());
    let left = |framing: &str| {
        let mut args = session.clone();
        args.extend(["--overwrite", "--framing", framing]);
        ok(&root, &args)["leftOut"].as_array().map_or(0, Vec::len)
    };
    let named = rendered["leftOut"].as_array().expect("a page with more widgets than fit names the rest");
    assert!(named.iter().all(|widget| widget.as_str().is_some_and(|widget| widget.starts_with("overview/"))), "{rendered}");
    assert_eq!((left("fit"), left("full")), (named.len(), 0), "fitting is the default, and the whole page leaves nothing out");
    assert!(left("viewport") > 0, "the page at screen size names what the frame cut off");
    let mut chosen = session.clone();
    chosen.extend(["--overwrite", "--slot", "overview/1:0,0,0.5,1", "--slot", "overview/2"]);
    assert!(ok(&root, &chosen).get("leftOut").is_none(), "a page draws the widgets asked for, and the others were not asked for");
    chosen.extend(["--slot", "overview/2"]);
    assert_eq!(cli(&root, &chosen).1["error"]["code"], "options.invalid", "one widget is drawn once");
}

#[test]
fn a_session_render_follows_the_header_only_for_its_own_history_and_unpinned_widgets() {
    use app_state::layout::{Cell, OptionValue, PlacementId, Reads, Share, ViewRef};
    use app_state::session::Role;
    let root = state_only("session-follow");
    let recording = root.path.join("campaign.battleplan");
    let other = root.path.join("other.battleplan");
    let revised = root.path.join("revised.battleplan");
    dashboard_base::test_fixtures::fixture_loads(&recording, b"session-follow", &[(0..21, 0), (5..16, 1), (40..51, 2)]);
    dashboard_base::test_fixtures::fixture_loads(&revised, b"session-follow", &[(0..21, 0), (5..16, 1), (40..52, 2)]);
    common::cached_fixture_recording(&other, b"unrelated", 48);
    let profile = root.path.join("profile");
    let config = platform::Folders::under(&profile, &profile).config().unwrap();
    std::fs::create_dir_all(&config).unwrap();
    let catalogue = app_shell::catalogue::build();
    let mut pages = catalogue.document();
    let card = |n| {
        let view = ViewRef { kind: "factories".into(), view: "country".into() };
        let cell = Cell { x: Share::new((n - 1) % 2, 2), y: ((n - 1) / 2) as u16 * 10, w: Share::new(1, 2), h: 10 };
        catalogue.placement(&view, PlacementId(n), Some(cell)).unwrap()
    };
    let mut pinned = card(2);
    pinned.options.insert("country".into(), OptionValue::Country(Some("ZZB".into())));
    let mut first = card(3);
    first.reads = Reads::Role(Role(0));
    let mut second = card(4);
    second.reads = Reads::Role(Role(1));
    let mut first_map = catalogue.placement(&app_shell::catalogue::map_view(), PlacementId(5), Some(card(5).cell)).unwrap();
    first_map.reads = Reads::Role(Role(0));
    pages.pages[0].layouts[0].placements = vec![card(1), pinned, first, second, first_map];
    std::fs::write(config.join("pages.json"), serde_json::to_vec(&app_state::document::Stored(pages)).unwrap()).unwrap();
    ok(&root, &["session", "start", "--from-profile", "--data", profile.to_str().unwrap()]);
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--hour", "10", "--session", "default"]);
    ok(&root, &["app", "show", "analytics", "--session", "default"]);
    let render = |path: &std::path::Path, widget, history: &[&str]| {
        let out = root.path.join("card.png");
        let target = format!("widget:overview/{widget}");
        let mut args = vec![
            "render", path.to_str().unwrap(), "--target", &target, "--hour", "10", "--size", "640x360",
            "--out", out.to_str().unwrap(), "--overwrite", "--session", "default",
        ];
        args.extend_from_slice(history);
        ok(&root, &args);
        blake3::hash(&std::fs::read(out).unwrap())
    };
    let before = render(&recording, 1, &[]);
    let pinned = render(&recording, 2, &[]);
    let header = format!("{}: {}", app_shell::header::HEADER, app_shell::header::CHOOSE_COUNTRY);
    let country = "Zedland (ZZA)";
    ok(&root, &["app", "click", &header, "--session", "default"]);
    ok(&root, &["app", "wait", "--shown", country, "--session", "default"]);
    ok(&root, &["app", "click", country, "--session", "default"]);
    assert_ne!(render(&recording, 1, &[]), before, "the following card now shows Zedland");
    assert_eq!(render(&recording, 2, &[]), pinned, "the pinned card keeps Bexmark");
    assert_eq!(render(&recording, 1, &["--branch", "0"]), before, "a different branch keeps its player");
    assert_eq!(render(&recording, 1, &["--join", "2:0"]), before, "the same tip with another parent keeps its player");
    assert_eq!(render(&revised, 1, &[]), before, "a later revision of the campaign starts with its own player");
    assert_eq!(render(&other, 1, &[]), before, "a different campaign starts with its own player");
    ok(&root, &["app", "open", other.to_str().unwrap(), "--hour", "10", "--session", "default"]);
    assert_eq!(render(&other, 4, &[]), before, "a widget assigned to the second campaign reads its shown player");
    let unavailable = render(&other, 3, &[]);
    assert_ne!(unavailable, before, "a widget assigned to the first campaign stays unavailable");
    assert_eq!(render(&revised, 3, &[]), unavailable, "a foreign revision cannot stand in for the first campaign");
    render(&other, 5, &[]);
}

#[test]
fn a_size_limited_export_reports_the_dimensions_encoded_in_the_file() {
    let root = dir("export-metadata");
    let recording = root.recording();
    let out = root.path.join("result.gif");
    let data = root.path.join("data");
    let result = ok(&root, &[
        "export", recording.to_str().unwrap(), "--target", "page:overview", "--from", "20", "--to", "21",
        "--speed", "15", "--fps", "15", "--size-limit", "10", "--out", out.to_str().unwrap(), "--data", data.to_str().unwrap(),
    ]);
    let gif = std::fs::read(out).unwrap();
    let width = u16::from_le_bytes([gif[6], gif[7]]);
    let height = u16::from_le_bytes([gif[8], gif[9]]);
    assert_eq!(result["size"], json!([width, height]));
    assert_eq!(result["fps"], 15);
}

#[test]
fn app_open_uses_the_requested_ancestry_and_rejects_invalid_joins_and_hours() {
    let root = state_only("open-history");
    let path = root.path.join("history.battleplan");
    dashboard_base::test_fixtures::fixture_loads(&path, b"agent-history", &[(0..21, 0), (5..16, 1), (40..51, 2)]);
    let file = path.to_str().unwrap();
    let histories = ok(&root, &["recording", "branches", file, "--join", "2:0"]);
    let original = ok(&root, &["recording", "branches", file]);
    let added = histories["branches"].as_array().unwrap().iter()
        .find(|branch| !original["branches"].as_array().unwrap().iter().any(|old| old["number"] == branch["number"]))
        .expect("choosing another parent makes a new tip");
    let branch = added["number"].to_string();
    ok(&root, &["session", "start", "history"]);
    ok(&root, &["app", "open", file, "--session", "history"]);
    let opened = ok(&root, &["app", "open", file, "--session", "history", "--join", "2:0", "--branch", &branch]);
    assert_eq!(opened["recording"]["branch"], added["number"]);
    let held = ok(&root, &["app", "open", file, "--session", "history", "--branch", &branch, "--hour", &added["end"]["hour"].to_string()]);
    assert_eq!(held["recording"]["branch"], added["number"], "a recording that is open keeps the history chosen for it");
    let profile = root.path.join("chosen");
    let config = platform::Folders::under(&profile, &profile).config().unwrap();
    std::fs::create_dir_all(&config).unwrap();
    let (recording, _) = app_shell::io::open(&path, &app_state::session::Joins::new()).unwrap();
    let joins = [(format!("{}:2", recording.origin), "0".to_owned()), (format!("{}:1", recording.origin), "999".to_owned())].into();
    let notes = app_state::session::CampaignNotes { campaigns: [(recording.id, app_state::session::Notes { joins, ..Default::default() })].into(), ..Default::default() };
    std::fs::write(config.join("campaign-notes.json"), serde_json::to_vec(&app_state::document::Stored(notes)).unwrap()).unwrap();
    ok(&root, &["session", "start", "saved", "--from-profile", "--data", profile.to_str().unwrap()]);
    let saved = ok(&root, &["app", "open", file, "--session", "saved", "--branch", &branch]);
    assert_eq!(saved["recording"]["branch"], added["number"], "a history choice the user saved is the one checked and opened");
    let other = root.path.join("other.battleplan");
    common::cached_fixture_recording(&other, b"agent-switch", 48);
    ok(&root, &["app", "open", other.to_str().unwrap(), "--session", "history", "--hour", "23"]);
    for invalid in ["2", "2:999"] {
        let (_, reply) = cli(&root, &["app", "open", file, "--session", "history", "--join", invalid]);
        assert_eq!(reply["error"]["code"], "join.invalid", "{reply}");
    }
    assert_eq!(ok(&root, &["app", "playback", "--session", "history"])["playhead"]["hour"], 23);
    let main = histories["main"].to_string();
    let switched = ok(&root, &["app", "open", file, "--session", "history", "--branch", &main, "--hour", "44"]);
    assert_eq!(switched["recording"]["branch"], histories["main"]);
    assert_eq!(switched["playhead"]["hour"], 44);
    let (_, reply) = cli(&root, &["app", "open", file, "--session", "history", "--hour", "999"]);
    assert_eq!(reply["error"]["code"], "hour.outside", "{reply}");
}

#[test]
fn app_open_checks_only_its_requested_recording_and_retries_a_repaired_file() {
    let root = state_only("open-retry");
    let bad = root.path.join("damaged.battleplan");
    let good = root.path.join("other.battleplan");
    std::fs::write(&bad, b"unreadable").unwrap();
    common::cached_fixture_recording(&good, b"agent-other", 48);
    ok(&root, &["session", "start", "retry"]);
    let (_, reply) = cli(&root, &["app", "open", bad.to_str().unwrap(), "--session", "retry"]);
    assert_eq!(reply["ok"], false, "{reply}");
    let opened = ok(&root, &["app", "open", good.to_str().unwrap(), "--session", "retry", "--hour", "17"]);
    assert_eq!(opened["playhead"]["hour"], 17);
    common::cached_fixture_recording(&bad, b"agent-repaired", 48);
    let retried = ok(&root, &["app", "open", bad.to_str().unwrap(), "--session", "retry", "--hour", "23"]);
    assert_eq!(retried["playhead"]["hour"], 23);
}

#[cfg(windows)]
pub(crate) fn crash(pid: u32) -> Result<(), String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
    // SAFETY: the handle is opened for this pid only, used once and closed.
    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if handle.is_null() {
            return Err(format!("opening it: {}", std::io::Error::last_os_error()));
        }
        let ended = TerminateProcess(handle, 1);
        let why = std::io::Error::last_os_error();
        CloseHandle(handle);
        if ended == 0 { Err(format!("terminating it: {why}")) } else { Ok(()) }
    }
}

#[cfg(not(windows))]
pub(crate) fn crash(pid: u32) -> Result<(), String> {
    let ended = Command::new("kill").args(["-9", &pid.to_string()]).output().map_err(|error| error.to_string())?;
    if ended.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&ended.stderr).into_owned()) }
}

#[test]
fn a_crashed_session_is_listed_gone_and_cleaned_by_stop() {
    let root = dir("crash");
    let started = ok(&root, &["session", "start", "crash-1"]);
    let pid = u32::try_from(started["pid"].as_u64().unwrap()).unwrap();
    crash(pid).unwrap_or_else(|why| panic!("the session host {pid} is killed: {why}"));
    let gone = (0..200).any(|_| ok(&root, &["session", "list", "crash-1"])["sessions"][0]["state"] == "gone");
    assert!(gone, "a killed session host is listed gone");
    let cleaned = ok(&root, &["session", "stop", "crash-1"]);
    assert_eq!(cleaned["cleaned"], json!(["crash-1"]));
    assert!(!PathBuf::from(started["folder"].as_str().unwrap()).exists());
}

#[test]
fn headless_widget_switches_restore_the_title_and_skip_settling() {
    let root = state_only("widget-switches");
    let recording = root.recording();
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--session", "default"]);
    let shown = ok(&root, &["app", "show", "analytics", "--session", "default"]);
    let number = shown["page"]["widgets"][0]["n"].as_u64().unwrap().to_string();
    let original = ok(&root, &["app", "widget", &number, "--session", "default"]);
    let changed = ok(&root, &["app", "widget", &number, "--session", "default", "--title", "Custom title"]);
    assert_eq!(changed["title"], "Custom title");
    let reset = ok(&root, &["app", "widget", &number, "--session", "default", "--no-title", "--no-settle"]);
    assert_eq!(reset["title"], original["title"]);
    assert_eq!(reset["settled"], false);
}

#[test]
fn a_widget_read_right_after_a_choice_gives_no_old_values_and_does_not_say_it_has_settled() {
    let root = state_only("widget-right-after");
    let recording = root.recording();
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--session", "default"]);
    let shown = ok(&root, &["app", "show", "page:economy", "--session", "default"]);
    let mut chosen = 0;
    for widget in shown["page"]["widgets"].as_array().unwrap() {
        let number = widget["n"].as_u64().unwrap().to_string();
        let read = |more: &[&str]| ok(&root, &[&["app", "widget", &number, "--session", "default", "--values"], more].concat());
        if !read(&[])["options"].as_array().unwrap().iter().any(|option| option["name"] == "country") {
            continue;
        }
        for country in ["country=ITA", "country=GER"] {
            let now = read(&["--option", country, "--no-settle"]);
            assert_eq!(now["settled"], false, "{country} was only just chosen: {now}");
            if now["body"] == "waiting" {
                assert_eq!(now["values"], json!([]), "{country}: the figures still shown answer another question");
            }
            chosen += 1;
        }
        let then = read(&["--option", "country=GER"]);
        assert_eq!((&then["settled"], then["body"] == "waiting"), (&json!(true), false), "{then}");
    }
    assert!(chosen > 0, "the page holds a widget that shows one country");
}

#[test]
fn playback_steps_use_the_whole_signed_distance_and_stop_at_branch_ends() {
    let root = state_only("step-distance");
    let recording = root.path.join("campaign.battleplan");
    dashboard_base::test_fixtures::fixture_loads(&recording, b"step-distance", &[(0..5, 0), (1202..1205, 1)]);
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--session", "default", "--hour", "3"]);
    let step = |distance: i64| {
        let result = ok(&root, &["app", "playback", "--step", &distance.to_string(), "--session", "default", "--no-settle"]);
        result["playhead"]["hour"].as_i64().unwrap()
    };
    assert_eq!(step(1200), 1203);
    assert_eq!(step(-1200), 3);
    assert_eq!(step(i64::MAX), 1204);
    assert_eq!(step(i64::MIN), 0);
    let both = ok(&root, &["app", "playback", "--seek", "1203", "--step", "-1200", "--session", "default"]);
    assert_eq!(both["playhead"]["hour"], 3);
}

#[test]
fn dev_widgets_expanded_before_playing_keeps_last_row_crops_full_size() {
    app_shell::install();
    let pages = app_shell::catalogue::build().document();
    let bottom = pages.shown().layout().placements.iter().max_by_key(|p| p.cell.y).unwrap().id.0;
    let target = format!("overview/{bottom}");
    let root = dir("widgets-expand-play");
    let recording = root.path.join("campaign.battleplan");
    let out = root.path.join("out");
    common::cached_fixture_recording(&recording, b"widgets-expand-play", 96);
    let result = ok(
        &root,
        &[
            "dev",
            "widgets",
            recording.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
            "--widget",
            "overview/1",
            "--widget",
            &target,
            "--state",
            "expanded",
            "--state",
            "playing",
            "--hour",
            "10",
            "--parallel",
            "1",
        ],
    );
    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(result["manifest"].as_str().unwrap()).unwrap()).unwrap();
    let last = manifest["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["page"] == "overview" && w["placement"] == bottom)
        .expect("last row widget in manifest");
    let files = last["files"].as_array().unwrap();
    for frame in ["playing-a-dark.png", "playing-b-dark.png"] {
        let entry = files.iter().find(|f| f["file"] == frame).unwrap_or_else(|| panic!("missing {frame} for {target}; manifest unpictured={}", manifest["unpictured"]));
        assert!(
            entry["reason"].as_str().is_none_or(|why| !why.contains("outside")),
            "{frame} for {target} lay outside frame: {entry}"
        );
        let size = entry["size"].as_array().unwrap();
        let (w, h) = (size[0].as_u64().unwrap(), size[1].as_u64().unwrap());
        assert!(w >= 400 && h >= 200, "{frame} for {target} was clipped to {w}x{h}: {entry}");
    }
}

use std::ffi::OsStr;
use std::ops::Range;
use std::path::Path;
use std::process::{Command, Output};

use dashboard_base::test_fixtures::{NamedCountry, game_folder, named_frame};
use replay_capture_spool::spool::Record;
use replay_recording::control::ControlRecord;
use replay_recording::identity::{Identity, Verification};
use replay_data::event_feed_rows::{EventFeedCounts, EventFeedCountry, EventFeedCoverage, EventFeedEvent, EventFeedHistoryRow, EventFeedScript, EventFeedSource, EventWindows};
use replay_data::rows::{CampaignRow, LocalPlayerRow, Recorded, TableId, TableRows};
use replay_frame::frame::{DecodedFrame, TableView};
use serde_json::Value;

pub const CAMPAIGN: &str = "5d1f6a2e-3b7c-4e8a-9f01-2c3d4e5f6a7b";
pub const MOD: &str = "zz";

const COUNTRIES: [NamedCountry; 2] = [
    NamedCountry { slot: 7, id: 701, tag: "ZZA", name_tag: "", colour: [0.25, 0.5, 0.75], group: "zeal", military: 5 },
    NamedCountry { slot: 8, id: 801, tag: "ZZB", name_tag: "", colour: [0.75, 0.35, 0.25], group: "calm", military: 3 },
];

const BASE_NAMES: (&str, &str) = ("localisation/english/zz_l_english.yml", "\u{feff}l_english:\n ZZA:0 \"Zedland\"\n zz_foot:0 \"Striders\"\n zz_arms_works:0 \"Arms Works\"\n");
const MORE_NAMES: &str = "\u{feff}l_english:\n ZZB:0 \"Bexmark\"\n";
const MOD_EQUIPMENT: &str = r#"equipments = {
    zz_walker_chassis = { is_archetype = yes }
    zz_tender_kit = { is_archetype = yes }
    zz_tender_kit_1 = { archetype = zz_tender_kit }
    zz_wing = { is_archetype = yes }
    zz_wing_1 = { archetype = zz_wing }
}"#;
const MOD_BATTALIONS: &str = r#"sub_units = {
    zz_assault = { group = zz_foot sprite = zz_walkers need = { zz_walker_chassis = 15 } }
    zz_tender = { group = zz_foot sprite = zz_supplies need = { zz_tender_kit_1 = 5 } }
}"#;
const EQUIPMENT_ICONS: &str = r#"spriteTypes = {
    spriteType = { name = "GFX_unit_zz_assault_icon_medium" texturefile = "gfx/interface/zz_assault.dds" }
    spriteType = { name = "GFX_unit_zz_walkers_icon_medium" texturefile = "gfx/interface/zz_walkers.dds" }
    spriteType = { name = "GFX_unit_zz_supplies_icon_medium" texturefile = "gfx/interface/zz_supplies.dds" }
    spriteType = { name = "GFX_military_industrial_organization_zz_walker_chassis" texturefile = "gfx/interface/zz_walker.dds" }
    spriteType = { name = "GFX_zz_wing_1_medium" texturefile = "gfx/interface/zz_wing_1.dds" }
    spriteType = { name = "GFX_archetype_zz_kit_medium" texturefile = "gfx/interface/zz_kit.dds" }
    spriteType = { name = "GFX_ZZA_zz_kit_medium" texturefile = "gfx/interface/zz_local_kit.dds" }
}"#;
const UNITS: (&str, &str) = ("common/units/zz_walkers.txt", "sub_units = {\n\tzz_walkers = {\n\t\tgroup = zz_foot\n\t}\n}\n");
const BUILDINGS: (&str, &str) = ("common/buildings/zz_factories.txt", "buildings = {\n\tzz_arms_works = { military_production = 1 }\n}\n");
pub const ACE_EVENT: &str = "zz_aces.1";
pub const PLAIN_EVENT: &str = "zz_aces.2";
const EVENTS: &str = r#"add_namespace = zz_aces
country_event = { id = zz_aces.1 title = zz_aces.1.t is_triggered_only = yes option = { name = zz_aces.1.a } }
country_event = { id = zz_aces.2 title = zz_aces.2.t is_triggered_only = yes option = { name = zz_aces.2.a } }"#;
const ACE_HOOKS: &str = "on_actions = { on_ace_promoted = { random_events = { 100 = zz_aces.1 } } }";
const DEFINES: (&str, &str) = ("mods/zz/common/defines/00_defines.lua", r#"NDefines = { NGame = { START_DATE = "1936.1.31.1", COMBAT_LOG_MAX_MONTHS = 7 } }"#);
const ENABLED: &str = r#"{"enabled_mods":["mod/zz.mod"],"disabled_dlcs":[]}"#;

pub struct Campaign {
    identity: Identity,
    pack: Vec<u8>,
}

impl Campaign {
    #[cfg(windows)]
    pub fn new(root: &Path) -> Self {
        Self::built(root, false, true, &[])
    }

    pub fn modded(root: &Path) -> Self {
        Self::built(root, true, true, &[])
    }

    pub fn relying_on_the_installation(root: &Path) -> Self {
        Self::built(root, true, false, &[DEFINES])
    }

    pub fn holding(root: &Path, files: &[(&str, &str)]) -> Self {
        Self::built(root, false, true, files)
    }

    fn built(root: &Path, modded: bool, carried: bool, more: &[(&str, &str)]) -> Self {
        dashboard_base::test_fixtures::game::enter();
        let game = root.join("game");
        let descriptor = format!("name=\"{MOD}\"\npath=\"{}\"\n", game.join("mods").join(MOD).display().to_string().replace('\\', "/"));
        let mut files: Vec<(&str, &str)> = vec![BASE_NAMES, UNITS, BUILDINGS];
        if modded {
            files.extend([
                ("user/mod/zz.mod", descriptor.as_str()),
                ("user/dlc_load.json", ENABLED),
                ("mods/zz/localisation/english/zz_mod_l_english.yml", MORE_NAMES),
                ("mods/zz/interface/zz_equipment.gfx", EQUIPMENT_ICONS),
                ("mods/zz/common/units/equipment/zz_equipment.txt", MOD_EQUIPMENT),
                ("mods/zz/common/units/zz_battalions.txt", MOD_BATTALIONS),
                ("mods/zz/events/zz_aces.txt", EVENTS),
                ("mods/zz/common/on_actions/zz_aces.txt", ACE_HOOKS),
            ]);
        } else {
            files.push(("localisation/english/zz_more_l_english.yml", MORE_NAMES));
        }
        files.extend(more);
        let (options, mut identity) = game_folder(&game, &files);
        identity.verification = Verification::Verified { launcher: identity.roster(), memory: identity.roster() };
        let gathered = content_reader_layers::gather(&content_reader_layers::GatherOptions {
            game_dir: options.options.game_dir.clone(),
            user_dir: options.options.user_dir.clone(),
            cache_dir: options.options.cache_dir.clone(),
            dlc_order: Some(Vec::new()),
        })
        .expect("the synthetic installation's content is gathered");
        let tables = dashboard_base::test_fixtures::game::executable().executable(b"test").build();
        let source = content_reader_layers::content::facts::Source { layers: &gathered.layers, withheld: Default::default(), loaded: Default::default() };
        let tables = Ok(engine_executable::executable_tables::recorded::encode(tables));
        let packed = if carried {
            content_reader_layers::content::facts::write(&source, &identity, tables, &options.options.cache_dir, &|| false, |layers| {
                content_reader_key_names::equipment_facts::gather(layers, content_reader_defines::defines::read)
            })
        } else {
            content_reader_layers::content::facts::write_manifest_only(&source, &identity, tables, "no equipment")
        };
        let (pack, _) = packed.expect("the game facts of the synthetic installation are packed");
        Self { identity, pack }
    }

    fn records(&self, hours: impl IntoIterator<Item = i32>) -> Vec<Record> {
        let mut records = dashboard_base::test_fixtures::records(1, hours.into_iter().map(frame).collect());
        let Record::SessionStart(session) = &mut records[0] else {
            unreachable!("a capture's records start with its session")
        };
        session.identity = self.identity.clone();
        records
    }

    pub fn with_events(&self, path: &Path, hours: Range<i32>) {
        let mut frames: Vec<DecodedFrame> = hours.map(frame).collect();
        let last = frames.last_mut().expect("the campaign holds an hour");
        last.tables[TableId::EventFeedHistory.index()] = TableView::Complete(TableRows::EventFeedHistory(vec![fired(last.hour, &[ACE_EVENT, PLAIN_EVENT])])).into();
        self.showing(path, frames);
    }

    pub fn without_a_fight(&self, path: &Path, hours: Range<i32>) {
        let quiet = |hour| {
            let mut frame = named_frame(hour, &COUNTRIES);
            for rows in [
                TableRows::LocalPlayer(vec![LocalPlayerRow { country: COUNTRIES[0].id, observer_country: 0 }]),
                TableRows::Players(Vec::new()),
                TableRows::OrdersGroups(Vec::new()),
                TableRows::CombatLogGroups(Vec::new()),
                TableRows::CombatLogManpower(Vec::new()),
            ] {
                let table = rows.table().index();
                frame.tables[table] = TableView::Complete(rows).into();
            }
            frame
        };
        self.showing(path, hours.map(quiet).collect());
    }

    pub fn showing(&self, path: &Path, mut frames: Vec<DecodedFrame>) {
        for frame in &mut frames {
            frame.tables[TableId::Campaign.index()] = TableView::Complete(TableRows::Campaign(vec![CampaignRow { id: CAMPAIGN.as_bytes().to_vec(), start: Default::default() }])).into();
        }
        let mut records = dashboard_base::test_fixtures::records(1, frames);
        let Record::SessionStart(session) = &mut records[0] else {
            unreachable!("a capture's records start with its session")
        };
        session.identity = self.identity.clone();
        replay_live::fixtures::record_with_facts(path, recorder_derive::writers(), CAMPAIGN.as_bytes(), &[records], self.pack.clone()).expect("the recording of these hours is written with its game facts");
    }

    pub fn uninterrupted(&self, path: &Path, hours: Range<i32>) {
        replay_live::fixtures::record_with_facts(path, recorder_derive::writers(), CAMPAIGN.as_bytes(), &[self.records(hours)], self.pack.clone()).expect("the uninterrupted recording is written with its game facts in hand, as the recorder writes it");
    }

    #[cfg(windows)]
    pub fn journal(&self, session: &Path, branch: u64, hours: Range<i32>, start: &replay_recording::identity::SessionStart) {
        let mut start = start.clone();
        start.identity.verification = Verification::Verified { launcher: start.identity.roster(), memory: start.identity.roster() };
        let mut records = dashboard_base::test_fixtures::records(branch, hours.map(|hour| DecodedFrame { branch, ..frame(hour) }).collect());
        let Record::BranchStart(began) = &mut records[1] else {
            unreachable!("a capture's branch starts after its session")
        };
        began.session = start.id;
        records[0] = Record::SessionStart(start);
        replay_live::fixtures::write_journal(&session.join(CAMPAIGN), 0, CAMPAIGN.as_bytes(), &[records], true).expect("the collector's journal is written");
    }

    #[cfg(windows)]
    pub fn spool(&self, output: &Path, hours: impl IntoIterator<Item = i32>, finished: bool) -> std::path::PathBuf {
        self.spool_in(output, "session-1", hours, finished, None)
    }

    #[cfg(windows)]
    pub fn spool_in(&self, output: &Path, name: &str, hours: impl IntoIterator<Item = i32>, finished: bool, game: Option<(u32, u64)>) -> std::path::PathBuf {
        let session = output.join("sessions").join(name);
        let mut hours: Vec<i32> = hours.into_iter().collect();
        let paused = hours.is_empty();
        if paused {
            hours.push(0);
        }
        let first = hours[0];
        let mut records = self.records(hours);
        let mut start = dashboard_base::test_fixtures::session(1);
        start.identity = self.identity.clone();
        if let Some(game) = game {
            (start.process_id, start.process_start_time) = game;
            records[0] = Record::SessionStart(start.clone());
            records.insert(2, Record::Control(ControlRecord::ClockWitness { session: start.id, qpc: 1, hour: first, load_signal: Some(1) }));
        }
        if paused {
            records.retain(|record| matches!(record, Record::SessionStart(_) | Record::BranchStart(_)));
        }
        replay_live::fixtures::write_journal(&session.join(CAMPAIGN), 0, CAMPAIGN.as_bytes(), &[records], finished).expect("the collector's journal is written");
        let facts = replay::campaign::encode_session_facts(&self.identity, &self.pack).expect("the session's game facts encode");
        std::fs::write(session.join(replay::campaign::SESSION_FACTS_FILE), facts).unwrap();
        let mut encoded = Vec::new();
        replay_recording::identity::IdentityCodec::encode(&start, &mut encoded).expect("the session start encodes");
        std::fs::create_dir_all(session.join("bin")).unwrap();
        let witness = replay_data::witness::TerminalWitness::prepared(start.id, start.process_start_time);
        std::fs::write(session.join(replay_data::witness::WITNESS_FILE_NAME), witness).unwrap();
        let config = serde_json::json!({ "session_id": start.id, "output_dir": session, "replay_dir": output, "session_start": encoded });
        std::fs::write(session.join("bin").join("collector.json"), serde_json::to_vec(&config).unwrap()).unwrap();
        session
    }

    pub fn go_on_in_another_journal(&self, session: &Path, hours: Range<i32>) {
        let mut records = self.records(hours);
        let Record::BranchStart(start) = &mut records[1] else {
            unreachable!("a capture's session is followed by its branch")
        };
        start.first_hour = 0;
        replay_live::fixtures::write_journal(&session.join(CAMPAIGN), 1, CAMPAIGN.as_bytes(), &[records], true).expect("the collector's next journal is written");
    }
}

pub fn fired(hour: i32, tokens: &[&str]) -> EventFeedHistoryRow {
    let mut start = 0;
    let events: Vec<EventFeedEvent> = (1..)
        .zip(tokens)
        .map(|(sequence, token)| {
            let script = EventFeedScript { token_start: start, token_len: token.len() as u32, instance: Some(sequence as u32), ..EventFeedScript::default() };
            start += script.token_len;
            EventFeedEvent {
                sequence,
                generation: 1,
                hour,
                source: EventFeedSource::ScriptEvent,
                actor: EventFeedCountry { reference: COUNTRIES[0].slot, id: COUNTRIES[0].id, instance: 0 },
                target: EventFeedCountry::default(),
                cause: Recorded::Value(Default::default()),
                script: Some(script),
            }
        })
        .collect();
    let count = events.len() as u64;
    EventFeedHistoryRow {
        generation: 1,
        read_hour: hour,
        coverage: EventFeedCoverage::Complete,
        counts: Some(EventFeedCounts { acquired: count, settled: count, ..EventFeedCounts::default() }),
        events,
        script_tokens: tokens.concat().into_bytes(),
        windows: Recorded::Value(EventWindows::default()),
        ..EventFeedHistoryRow::default()
    }
}

fn frame(hour: i32) -> DecodedFrame {
    let mut frame = named_frame(hour, &COUNTRIES);
    frame.tables[TableId::Campaign.index()] = TableView::Complete(TableRows::Campaign(vec![CampaignRow { id: CAMPAIGN.as_bytes().to_vec(), start: Default::default() }])).into();
    super::rich::enrich(hour, &mut frame);
    frame
}

pub fn command(root: &Path) -> Command {
    let mut command = Command::new(super::battleplan());
    command.env("BATTLEPLAN_CLI_SHIM", "1");
    apart(&mut command, root);
    command
}

pub fn apart(command: &mut Command, root: &Path) {
    let elsewhere = root.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    command.env_remove("BATTLEPLAN_GAME_DIR").env_remove("BATTLEPLAN_USER_DIR");
    for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
        command.env(name, &elsewhere);
    }
}

pub fn envelope(output: &Output) -> Value {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout.lines().rev().find(|line| line.starts_with('{')).unwrap_or_else(|| panic!("no JSON envelope on stdout:\n{stdout}\n{}", String::from_utf8_lossy(&output.stderr)));
    serde_json::from_str(line).unwrap_or_else(|e| panic!("the last line is not one JSON envelope: {e}\n{stdout}"))
}

pub fn read<I, S>(root: &Path, args: I) -> Value
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    envelope(&command(root).args(args).output().expect("the program starts"))
}

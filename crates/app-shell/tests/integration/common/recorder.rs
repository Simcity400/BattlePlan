use std::ffi::OsStr;
use std::ops::Range;
use std::path::Path;
use std::process::{Command, Output};

use dashboard_base::test_fixtures::{NamedCountry, game_folder, named_frame};
use replay_capture_spool::spool::Record;
use replay_data::identity::{Identity, Verification};
use replay_data::rows::{CampaignRow, TableId, TableRows};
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
const UNITS: (&str, &str) = ("common/units/zz_walkers.txt", "sub_units = {\n\tzz_walkers = {\n\t\tgroup = zz_foot\n\t}\n}\n");
const BUILDINGS: (&str, &str) = ("common/buildings/zz_factories.txt", "buildings = {\n\tzz_arms_works = { military_production = 1 }\n}\n");
const ENABLED: &str = r#"{"enabled_mods":["mod/zz.mod"],"disabled_dlcs":[]}"#;

pub struct Campaign {
    identity: Identity,
    pack: Vec<u8>,
}

impl Campaign {
    #[cfg(windows)]
    pub fn new(root: &Path) -> Self {
        Self::built(root, false)
    }

    pub fn modded(root: &Path) -> Self {
        Self::built(root, true)
    }

    fn built(root: &Path, modded: bool) -> Self {
        dashboard_core::test_fixtures::game::enter();
        let game = root.join("game");
        let descriptor = format!("name=\"{MOD}\"\npath=\"{}\"\n", game.join("mods").join(MOD).display().to_string().replace('\\', "/"));
        let mut files: Vec<(&str, &str)> = vec![BASE_NAMES, UNITS, BUILDINGS];
        if modded {
            files.extend([("user/mod/zz.mod", descriptor.as_str()), ("user/dlc_load.json", ENABLED), ("mods/zz/localisation/english/zz_mod_l_english.yml", MORE_NAMES)]);
        } else {
            files.push(("localisation/english/zz_more_l_english.yml", MORE_NAMES));
        }
        let (options, mut identity) = game_folder(&game, &files);
        identity.verification = Verification::Verified { launcher: identity.roster(), memory: identity.roster() };
        let gathered = content_reader_layers::gather(&content_reader_layers::GatherOptions {
            game_dir: options.options.game_dir.clone(),
            user_dir: options.options.user_dir.clone(),
            cache_dir: options.options.cache_dir.clone(),
            dlc_order: Some(Vec::new()),
        })
        .expect("the synthetic installation's content is gathered");
        let tables = dashboard_core::test_fixtures::game::executable().executable(b"test").build();
        let source = content_reader_layers::content::facts::Source { layers: &gathered.layers, withheld: Default::default(), loaded: Default::default() };
        let (pack, _) = content_reader_layers::content::facts::write(
            &source,
            &identity,
            Ok(engine_executable::executable_tables::recorded::encode(tables)),
            &options.options.cache_dir,
            &|| false,
            content_reader_key_names::equipment_facts::gather,
        )
        .expect("the game facts of the synthetic installation are packed");
        Self { identity, pack }
    }

    fn records(&self, hours: Range<i32>) -> Vec<Record> {
        let mut records = dashboard_core::test_fixtures::records(1, hours.map(frame).collect());
        let Record::SessionStart(session) = &mut records[0] else {
            unreachable!("a capture's records start with its session")
        };
        session.identity = self.identity.clone();
        records
    }

    pub fn uninterrupted(&self, path: &Path, hours: Range<i32>) {
        replay::campaign::fixtures::record(path, recorder_derive::writers(), CAMPAIGN.as_bytes(), &[self.records(hours)]).expect("the uninterrupted recording is written");
        replay::campaign::live::revise(path, None, Some(&self.pack), true).expect("the uninterrupted recording carries its game facts");
    }

    #[cfg(windows)]
    pub fn spool(&self, output: &Path, hours: Range<i32>, finished: bool) -> std::path::PathBuf {
        let session = output.join("sessions").join("session-1");
        replay::campaign::fixtures::write_journal(&session.join(CAMPAIGN), 0, CAMPAIGN.as_bytes(), &[self.records(hours)], finished).expect("the collector's journal is written");
        let facts = replay::campaign::encode_session_facts(&self.identity, &self.pack).expect("the session's game facts encode");
        std::fs::write(session.join(replay::campaign::SESSION_FACTS_FILE), facts).unwrap();
        let mut start = dashboard_core::test_fixtures::session(1);
        start.identity = self.identity.clone();
        let mut encoded = Vec::new();
        replay_data::identity::IdentityCodec::encode(&start, &mut encoded).expect("the session start encodes");
        std::fs::create_dir_all(session.join("bin")).unwrap();
        let witness = replay_data::witness::TerminalWitness::prepared(start.id, start.process_start_time);
        std::fs::write(session.join(replay_data::witness::WITNESS_FILE_NAME), witness).unwrap();
        let config = serde_json::json!({ "session_id": start.id, "output_dir": session, "replay_dir": output, "session_start": encoded });
        std::fs::write(session.join("bin").join("collector.json"), serde_json::to_vec(&config).unwrap()).unwrap();
        session
    }
}

fn frame(hour: i32) -> DecodedFrame {
    let mut frame = named_frame(hour, &COUNTRIES);
    frame.tables[TableId::Campaign.index()] = TableView::Complete(TableRows::Campaign(vec![CampaignRow { id: CAMPAIGN.as_bytes().to_vec(), start: Default::default() }])).into();
    super::rich::enrich(hour, &mut frame);
    frame
}

pub fn command(root: &Path) -> Command {
    let elsewhere = root.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let mut command = Command::new(super::battleplan());
    command.env("BATTLEPLAN_CLI_SHIM", "1");
    for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
        command.env(name, &elsewhere);
    }
    command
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

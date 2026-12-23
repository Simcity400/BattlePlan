use std::path::PathBuf;
use std::sync::Arc;

use app_shell::details::{layout, navy, reader, war_windows};
use app_state::Machine;
use app_state::details::{Area, Details, DetailsEvent, Opening, Origin, Shown};
use app_state::layout::PlacementId;
use dashboard_base::test_fixtures::{CAMPAIGN, fixture_loads_with_files};
use replay_data::rows::{
    FactionMemberRow, FactionRow, FleetRow, NavalRepairCountryRow, NavalRepairTaskForceRow, NavalTaskForceCompositionRow, Recorded, ShipRow, TableRows, TaskForceCounterInputRow, TaskForceRow,
};
use replay_frame::frame::{DecodedFrame, TableView};
use widget_core::tooltip::{TipRow, Tooltip};

const TEXT: &str = "\u{feff}l_english:
 ZZA:0 \"Zedland\"
 ZZB:0 \"Bexmark\"
 zz_cutter:0 \"Zed Cutter\"
 zz_lugger:0 \"Zed Lugger\"
 NAVAL_MISSION_NAME_HOLD:0 \"Zed Waits\"
 NAVAL_MISSION_NAME_CONVOY_RAIDING:0 \"Zed Raids\"
 SHIP_ENGAGEMENT_BUTTON_AGGRESSIVENESS_1:0 \"Zed Shyly\"
 SHIP_ENGAGEMENT_BUTTON_AGGRESSIVENESS_4:0 \"Zed Boldly\"
 NAVY_REPAIR_POLICY_1:0 \"Mending rank -\u{a0}Little.\\nZed explains.\"
 NAVY_REPAIR_POLICY_2:0 \"Mending rank -\u{a0}Some.\\nZed explains.\"
 NAVY_REPAIR_POLICY_3:0 \"Mending rank -\u{a0}Plenty.\\nZed explains.\"
";

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn facts(name: &str, hours: i32, at: i32, (endpoint, subject): (&str, &str), extra: &dyn Fn(i32) -> Vec<TableRows>) -> Tooltip {
    let folder = Folder(std::env::temp_dir().join(format!("bp-fact-window-{name}-{}", std::process::id())));
    std::fs::create_dir_all(&folder.0).unwrap();
    let path = folder.0.join("native.battleplan");
    let first = dataset::definitions::game_start_hour("1936.1.1").unwrap();
    let files = [
        ("common/defines/00_defines.lua", "NDefines = { NGame = { START_DATE = \"1936.1.1.1\" } }"),
        ("common/units/zz_ships.txt", "sub_units = {\n\tzz_cutter = {\n\t\tgroup = zz_deck\n\t}\n\tzz_lugger = {\n\t\tgroup = zz_deck\n\t}\n}\n"),
        ("localisation/english/zz_l_english.yml", TEXT),
    ];
    fixture_loads_with_files(&path, CAMPAIGN, &[(first..first + hours, 0)], &files, &|hour, frame: &mut DecodedFrame| {
        for rows in extra(hour - first) {
            let at = rows.table().index();
            frame.tables[at] = TableView::Complete(rows).into();
        }
    });
    let opened = app_shell::native::Native::open(&path, app_shell::native::campaign(&path).unwrap(), &app_state::session::Joins::new()).unwrap();
    let branch = opened.recording.branches[0].id;
    let shared = opened.native.live(branch).unwrap();
    let shown = Shown { recording: opened.recording.id.clone(), revision: opened.recording.revision, branch };
    let mut details = Details::default();
    let _ = details.step(DetailsEvent::Viewport(Area::new(0.0, 40.0, 1280.0, 760.0)));
    let _ = details.step(DetailsEvent::Shown(Some(shown.clone())));
    let spec = app_shell::details::spec(endpoint).expect("the window is registered");
    let _ = details.step(DetailsEvent::Open(Opening {
        endpoint: endpoint.into(),
        subject: subject.into(),
        title: "Window".into(),
        from: Origin::Widget { placement: PlacementId(1), key: 1 },
        source: Some(Area::new(120.0, 140.0, 180.0, 32.0)),
        size: spec.size,
        fit: spec.fit,
        shown,
        hour: first + at,
        stamp: 1,
        parent: None,
        pauses: false,
        playing: false,
        clock: Default::default(),
    }));
    let jobs = reader::Readers::default().follow(&details);
    reader::run(&jobs[0], || Ok(Arc::clone(&shared))).1
}

fn said(row: &TipRow) -> (&str, String) {
    (&row.label, row.value.printed().0)
}

fn mixed(row: &TipRow) -> Vec<(&str, u64)> {
    row.mix.iter().map(|share| (share.name.as_str(), share.amount)).collect()
}

#[test]
fn a_fleet_window_lists_each_task_force_once_under_its_fleet_with_its_mission_engagement_and_ships() {
    let (fleet, raiders, idle, late) = (11, 21, 22, 23);
    let named = |id, rule, name: &[u8]| TaskForceCounterInputRow { task_force: id, engagement_rule: rule, name: Recorded::Value(Some(name.to_vec())), ..Default::default() };
    let class = |task_force, ordinal, sub_unit, amount| NavalTaskForceCompositionRow { task_force, kind: 1, ordinal, sub_unit, role: 1, definition: -1, amount };
    let facts = facts("fleet", 2, 1, (app_shell::details::drill::NAVY, "ZZA#7"), &|_| {
        vec![
            TableRows::Fleets(vec![FleetRow { id: fleet, owner: 701, name: Recorded::Value(Some(b"Zed Home Fleet".to_vec())), ..Default::default() }]),
            TableRows::TaskForces(vec![
                TaskForceRow { id: raiders, fleet, roster_owner: 701, logical_owner: 701, mission: 3, ..Default::default() },
                TaskForceRow { id: idle, roster_owner: 701, logical_owner: 701, ..Default::default() },
                TaskForceRow { id: late, roster_owner: 701, logical_owner: 701, ..Default::default() },
            ]),
            TableRows::TaskForceCounterInputs(vec![named(raiders, 3, b"1st Zed Flotilla"), named(idle, 0, b"2nd Zed Flotilla"), named(late, 0, b"3rd Zed Flotilla")]),
            TableRows::Ships([raiders, raiders, raiders, idle, late].into_iter().zip(31..).map(|(task_force, id)| ShipRow { id, task_force, ..Default::default() }).collect()),
            TableRows::NavalRepairTaskForces(vec![
                NavalRepairTaskForceRow { task_force: raiders, repair_mode: 3, repair_split: 1, ..Default::default() },
                NavalRepairTaskForceRow { task_force: idle, repair_mode: 5, ..Default::default() },
                NavalRepairTaskForceRow { task_force: late, repair_mode: 5, ..Default::default() },
            ]),
            TableRows::NavalTaskForceComposition(vec![class(raiders, 0, 1, 2), class(raiders, 1, 2, 1), class(idle, 0, 2, 1), class(late, 0, 2, 1)]),
            TableRows::NavalRepairCountries(vec![NavalRepairCountryRow { country: 701, max_factories_for_repair: 0, max_allowed_dockyards_to_repair: 5, num_used_dockyards: 1 }]),
        ]
    });
    assert_eq!(facts.title, "Zedland Navy");
    assert_eq!(layout::dated(&facts).as_deref(), Some("1 Jan 1936"), "the window is dated by its day");
    let rows: Vec<(&str, String)> = facts.rows.iter().map(said).collect();
    assert_eq!(
        rows,
        [
            ("5 Ships", format!("1 / 5 {}", navy::DOCKYARDS)),
            (navy::TASK_FORCE, navy::SHIPS.to_owned()),
            ("Zed Home Fleet", String::new()),
            ("1st Zed Flotilla", "3".to_owned()),
            (navy::SPLITS, String::new()),
            (navy::UNASSIGNED, "2".to_owned()),
            ("2nd Zed Flotilla", "1".to_owned()),
            ("3rd Zed Flotilla", "1".to_owned()),
        ],
        "each task force has one row under its fleet, another only for orders that are set, and a fleet of one task force does not repeat its ships"
    );
    assert_eq!(facts.rows[3].cells, ["Zed Raids", "Zed Boldly", "Plenty"], "its mission, engagement rule and repair priority, in the game's words");
    assert_eq!(facts.rows[6].cells, ["Zed Waits", "Zed Shyly", ""], "a setting the game has no words for is blank, never its raw key");
    assert_eq!(mixed(&facts.rows[3]), [("Zed Cutter", 2), ("Zed Lugger", 1)]);
    assert_eq!(mixed(&facts.rows[0]), [("Zed Cutter", 2), ("Zed Lugger", 3)], "the country's ships by class add up its task forces");
    assert_eq!(facts.rows[3].mix[1].paint, facts.rows[0].mix[1].paint, "a class keeps one colour through the window");
}

#[test]
fn a_faction_window_dates_its_members_by_the_day_and_keeps_former_members_apart() {
    let facts = facts("faction", 60, 55, (reader::FACTION, "faction#1"), &|hour| {
        let mut members = vec![FactionMemberRow { country: 701, faction: 1, ordinal: 0 }];
        if (26..50).contains(&hour) {
            members.push(FactionMemberRow { country: 801, faction: 1, ordinal: 1 });
        }
        vec![TableRows::Factions(vec![FactionRow { id: 1, name: b"Zenith Accord".to_vec(), ..Default::default() }]), TableRows::FactionMembers(members)]
    });
    assert_eq!(facts.title, "Zenith Accord");
    let rows: Vec<(&str, String)> = facts.rows.iter().map(said).collect();
    assert_eq!(
        rows,
        [
            (war_windows::LEADER, "Zedland".to_owned()),
            (war_windows::FOUNDED, "Before 1 Jan 1936".to_owned()),
            (war_windows::MEMBERS, String::new()),
            ("Zedland", "Before 1 Jan 1936".to_owned()),
            (war_windows::FORMER_MEMBERS, String::new()),
            ("Bexmark", "2\u{2013}3 Jan 1936".to_owned()),
        ],
        "no row is blank and none carries an hour"
    );
}

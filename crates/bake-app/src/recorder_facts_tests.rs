use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use dataset::testing::{Campaign, recording, snapshot};
use replay_recording::columnar_frames::Recording;
use widget_core::TextValue;
use widget_core::model::Cell;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Dir {
    let path = std::env::temp_dir().join(format!("bake-recorder-facts-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    Dir(path)
}

struct Both {
    today: dataset::Facts,
    recorder: dataset::Facts,
}

fn both(root: &Dir, files: &[(&str, &str)]) -> Both {
    dashboard_base::test_fixtures::game::enter();
    let (path, options) = dashboard_base::test_fixtures::recording_with_facts(&root.0, files);
    let key = dashboard_base::SourceKey { source_id: "recorder-facts-test".into(), revision: path.display().to_string() };
    let source = &Arc::new(dashboard_base::Source::open_choosing(key, path, &BTreeMap::new(), &std::sync::atomic::AtomicBool::new(false)).unwrap());
    let today = source.in_scope(|| dataset::Facts {
        names: Arc::new(dashboard_base::content::names(source, Some(&options))),
        definitions: Arc::new(dashboard_base::content::definitions(source, Some(&options))),
        ..dataset::Facts::default()
    });
    let replay = source.replay_ref();
    let at = replay.fact_packs.len() - 1;
    let mut pack = vec![0; usize::try_from(replay.fact_packs[at].stored).unwrap()];
    replay.read_facts(at, 0, &mut pack).unwrap();
    let recorder = recording_facts::facts(Some((recording_facts::SESSION_FACTS_FORMAT, Arc::new(pack))), Some(&replay.identity), None);
    Both { today, recorder }
}

type Kept = BTreeMap<i32, Vec<(String, Vec<(String, Cell)>)>>;

fn kept(form: &str, facts: &dataset::Facts, hours: u32, recorded: Recording) -> Kept {
    let decl = recorder_forms::decl::decl_of(form).unwrap();
    let registration = recorder_forms::registration(form).unwrap();
    let descriptor = registration.descriptor();
    let [instance] = recorder_forms::instances(descriptor).try_into().unwrap();
    let last = i32::try_from(hours).unwrap() - 1;
    let campaign = Campaign { facts: facts.clone(), recording: recorded, stretches: vec![(0, 0, last)], span: timeline::Span::new(0, last).unwrap(), witnessed: BTreeMap::new() };
    bake::testing::states(&campaign, registration, &instance)
        .into_iter()
        .map(|(hour, state)| {
            let table = &state.table;
            let columns: Vec<(usize, &str)> =
                table.columns().iter().enumerate().filter(|(_, column)| descriptor.column(&column.key).is_none_or(|spec| recorder_forms::decl::kept(decl, spec))).map(|(at, column)| (at, &*column.key)).collect();
            let rows = table.rows().iter().map(|row| (row.key.as_str().to_owned(), columns.iter().map(|&(at, key)| (key.to_owned(), row.cells[at].clone())).collect())).collect();
            (hour, rows)
        })
        .collect()
}

fn not_recorded(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(TextValue::NotRecorded(why)) => Some(why.as_str()),
        _ => None,
    }
}

#[test]
fn research_technologies_folded_with_the_recorders_facts_keep_todays_rows_and_folders_and_name_a_folder_triggers_decide() {
    use replay_data::rows::{ResearchAssignmentRow, TableId};
    let root = dir("technologies");
    let facts = both(
        &root,
        &[
            ("common/defines/zz_tech.lua", "NDefines={NGame={MAX_SCRIPTED_LOC_RECURSION=23}}"),
            ("common/terrain/zz_terrain.txt", "categories = {
 zz_flat = { }
}
"),
            ("common/technology_tags/zz_tags.txt", "technology_folders = {\n zz_optics_folder = { ledger = civilian }\n zz_hidden_folder = { available = { always = no } }\n}\n"),
            ("common/units/equipment/zz_eq.txt", "equipments = {\n zz_prism_eq = { is_archetype = yes type = infantry }\n zz_prism_eq_1 = { archetype = zz_prism_eq }\n}\n"),
            (
                "common/technologies/zz_tech.txt",
                "technologies = {\n\
                 zz_optic_relay = { folder = { name = zz_optics_folder position = { x = 0 y = 0 } } }\n\
                 zz_prism_tech = {\n enable_equipments = { zz_prism_eq_1 }\n folder = { name = zz_hidden_folder position = { x = 0 y = 0 } }\n folder = { name = zz_optics_folder position = { x = 1 y = 0 } }\n }\n\
                 zz_loose_tech = { folder = { name = zz_missing_folder position = { x = 0 y = 0 } } }\n\
                 }\n",
            ),
            ("interface/zz_tech.gfx", "spriteTypes = {\n spriteType = { name = \"GFX_zz_optic_relay_medium\" texturefile = \"gfx/zz/optic.dds\" }\n}\n"),
            ("localisation/english/zz_tech_l_english.yml", "\u{feff}l_english:\n zz_optics_folder:0 \"Optics\"\n zz_optic_relay:0 \"Optic Relay\"\n"),
        ],
    );
    let tokens: [&[u8]; 5] = [b"zz_optic_relay", b"zz_prism_tech", b"zz_loose_tech", b"zz_unknown_tech", b""];
    let rec = || recording(4, |s, hour| {
        let held = if hour < 2 { 2 } else { tokens.len() };
        let rows: Vec<ResearchAssignmentRow> = tokens[..held]
            .iter()
            .zip(1u32..)
            .map(|(token, handle)| ResearchAssignmentRow { holder_slot: 0, holder_id: 900, index: handle, lane: 0, technology_handle: 40 + handle, database_index: 0, token: token.to_vec(), outcome: ResearchAssignmentRow::ACTIVE, ..Default::default() })
            .collect();
        snapshot(s, TableId::ResearchAssignments, &rows);
    });
    let today = kept("research.technologies", &facts.today, 4, rec());
    let recorder = kept("research.technologies", &facts.recorder, 4, rec());
    assert_eq!(today.keys().collect::<Vec<_>>(), recorder.keys().collect::<Vec<_>>());
    let mut by_trigger = 0;
    for (hour, rows) in &today {
        let theirs = &recorder[hour];
        assert_eq!(rows.iter().map(|(key, _)| key).collect::<Vec<_>>(), theirs.iter().map(|(key, _)| key).collect::<Vec<_>>(), "hour {hour}: the same rows exist");
        assert_eq!(rows.len(), if *hour < 2 { 2 } else { 5 }, "hour {hour}");
        for ((key, ours), (_, theirs)) in rows.iter().zip(theirs) {
            let token = ours.iter().find(|(column, _)| column == "token").map(|(_, cell)| cell.clone());
            if token == Some(Cell::Text(TextValue::Known(widget_core::Text::new("zz_prism_tech").unwrap()))) {
                for ((column, today_cell), (_, cell)) in ours.iter().zip(theirs) {
                    if column == "token" {
                        assert_eq!(cell, today_cell);
                        continue;
                    }
                    assert_eq!(today_cell, &Cell::Text(TextValue::Known(widget_core::Text::new(if column == "folder-name" { "Optics" } else { "zz_optics_folder" }).unwrap())), "hour {hour} {key} {column}: today the trigger world places it");
                    assert_eq!(not_recorded(cell), Some(recording_facts::definitions::FOLDER_BY_TRIGGER), "hour {hour} {key} {column}: the recorder says it is not recorded, and why");
                }
                by_trigger += 1;
                continue;
            }
            assert_eq!(ours, theirs, "hour {hour} {key}: every kept column is today's");
        }
    }
    assert_eq!(by_trigger, 4, "the technology placed first in a folder with a trigger is met every hour");
}

fn same_rows_and_kept_columns(form: &str, today: &Kept, recorder: &Kept) {
    assert_eq!(today.keys().collect::<Vec<_>>(), recorder.keys().collect::<Vec<_>>(), "{form}: the same hours");
    for (hour, rows) in today {
        assert_eq!(rows, &recorder[hour], "{form} hour {hour}: the same rows and kept columns");
    }
}

#[test]
fn faction_names_folded_with_the_recorders_facts_start_todays_name_runs_at_todays_hours() {
    use replay_data::rows::{FactionRow, LexicalTokenRow, TableId};
    let root = dir("faction-names");
    let facts = both(
        &root,
        &[
            ("common/factions/templates/zz.txt", "zz_pact={name={localization_key=ZZ_PACT_ROOT ID=token:zz_first}} zz_scripted={name=ZZ_SCRIPTED_PACT} zz_plain={name=ZZ_PLAIN_PACT}"),
            ("localisation/english/zz_l_english.yml", "\u{feff}l_english:\n ZZ_PACT_ROOT:0 \"Pact of $ID$\"\n ZZ_SCRIPTED_PACT:0 \"[ROOT.GetName] Pact\"\n ZZ_PLAIN_PACT:0 \"Plain Pact\"\n"),
        ],
    );
    let rec = || {
        recording(6, |s, hour| {
            let mut tokens = vec![
                LexicalTokenRow { token: 10, literal: b"zz_pact".to_vec() },
                LexicalTokenRow { token: 11, literal: b"zz_scripted".to_vec() },
                LexicalTokenRow { token: 13, literal: b"zz_absent".to_vec() },
                LexicalTokenRow { token: 14, literal: b"zz_plain".to_vec() },
            ];
            if hour >= 1 {
                tokens.push(LexicalTokenRow { token: 12, literal: b"zz_first".to_vec() });
            }
            snapshot(s, TableId::LexicalTokens, &tokens);
            let (template, name): (u32, &[u8]) = match hour {
                0 | 1 => (10, b""),
                2 => (11, b""),
                3 => (14, b""),
                4 => (14, b"Inkbound"),
                _ => (10, b""),
            };
            snapshot(
                s,
                TableId::Factions,
                &[
                    FactionRow { id: 5, name: name.to_vec(), template_token: Some(template), ..Default::default() },
                    FactionRow { id: 6, name: b"Quill League".to_vec(), template_token: Some(14), ..Default::default() },
                    FactionRow { id: 7, template_token: Some(13), ..Default::default() },
                    FactionRow { id: 8, template_token: None, ..Default::default() },
                ],
            );
        })
    };
    let today = kept("wars.faction-names", &facts.today, 6, rec());
    let recorder = kept("wars.faction-names", &facts.recorder, 6, rec());
    let runs = today[&5].iter().filter(|(key, _)| key.starts_with("faction#5/at/")).count();
    assert_eq!(runs, 6, "faction 5 starts a run each hour its name changes, including the hour its bound token is first spelled: {:?}", today[&5]);
    same_rows_and_kept_columns("wars.faction-names", &today, &recorder);
}

#[test]
fn idea_names_folded_with_the_recorders_facts_give_todays_rows_and_kept_columns() {
    use dataset::testing::holder;
    use replay_data::rows::{ActiveIdeaRow, CountryAppearanceRow, HiredAdvisorRow, TableId, TagNameRow};
    let root = dir("idea-names");
    let facts = both(
        &root,
        &[
            ("common/defines/zz.lua", "NDefines={NGame={MAX_SCRIPTED_LOC_RECURSION=23},NCharacter={OFFICER_CORP_ADVISOR_ENTRIES_IN_MENU={}}}"),
            ("common/idea_tags/zz.txt", "idea_categories = { zz_council = { slot = zz_seat } zz_cabinet = { character_slot = zz_chair } }"),
            ("common/ideas/zz.txt", "ideas = { zz_seat = { zz_quill_act = { name = ZZ_QUILL_NAME } zz_ink_act = { } } }"),
            ("localisation/english/zz_l_english.yml", "\u{feff}l_english:\n ZZ_QUILL_NAME:0 \"Quill Act\"\n zz_ink_act:0 \"Ink Act\"\n KRR_zz_ink_act:0 \"Kestrel Ink Act\"\n zz_seat:0 \"Seat\"\n"),
        ],
    );
    let rec = || {
        recording(4, |s, hour| {
            snapshot(s, TableId::TagNames, &[TagNameRow { number: 1, tag: b"KRR".to_vec() }, TagNameRow { number: 2, tag: b"MNN".to_vec() }]);
            snapshot(s, TableId::TagHolders, &[holder("KRR", 1, 0, 101), holder("MNN", 2, 1, 102)]);
            snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: 101, cosmetic_tag: if hour >= 2 { b"KRR_REFORM".to_vec() } else { Vec::new() }, ..Default::default() }, CountryAppearanceRow { country: 102, ..Default::default() }]);
            let mut ideas = vec![
                ActiveIdeaRow { country: 101, ordinal: 0, token: b"zz_quill_act".to_vec() },
                ActiveIdeaRow { country: 101, ordinal: 1, token: b"zz_ink_act".to_vec() },
                ActiveIdeaRow { country: 101, ordinal: 2, token: b"zz_unknown_idea".to_vec() },
            ];
            if hour >= 1 {
                ideas.push(ActiveIdeaRow { country: 102, ordinal: 0, token: b"zz_ink_act".to_vec() });
            }
            snapshot(s, TableId::ActiveIdeas, &ideas);
            snapshot(s, TableId::HiredAdvisors, &[HiredAdvisorRow { country: 102, ordinal: 0, character: 0, idea: b"zz_unknown_advisor".to_vec(), slot: b"zz_chair".to_vec() }]);
            snapshot(s, TableId::Characters, &Vec::<replay_data::rows::CharacterRow>::new());
            snapshot(s, TableId::LexicalTokens, &Vec::<replay_data::rows::LexicalTokenRow>::new());
        })
    };
    let today = kept("politics.idea-names", &facts.today, 4, rec());
    let recorder = kept("politics.idea-names", &facts.recorder, 4, rec());
    let rows: Vec<&str> = today[&3].iter().map(|(key, _)| key.as_str()).collect();
    assert!(rows.iter().any(|key| key.starts_with("KRR/")) && rows.iter().any(|key| key.starts_with("MNN/")), "today both countries holding the unnamed idea have a row: {rows:?}");
    same_rows_and_kept_columns("politics.idea-names", &today, &recorder);
}

use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{
    CharacterInfo, Decision, DefinitionSource, Definitions, DoctrineChoice, DoctrineFolderInfo, DoctrineReward, DoctrineSubInfo, Focus, Goal, Hasher,
    Idea, LeaderTrait, Operation, ResearchFolder, SpecialProjectInfo, Sprite, TechnologyDetails, TokenOf,
};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Names};
use replay_data::rows::{
    CharacterPortrait, CharacterPortraitRow, CharacterRow, CountryLinkRow, DoctrineFolderRow, DoctrineTrackRow, LexicalTokenRow, PORTRAIT_LARGE,
    ProjectHistoryRow, ProjectProgramRow, ProjectRow, ProjectState, Recorded, ResearchAssignmentRow, ResearchCoverageRow, ResearchInputRow,
    ResearchModifierRow, SliceReadRow, TableId, TagNameRow,
};
use timeline::Span;

struct PinDefs;

impl DefinitionSource for PinDefs {
    fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
    fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
    fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
    fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
    fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
    fn sprite(&self, name: &str) -> Result<Option<Sprite>, String> {
        Ok(matches!(name, "GFX_zz_optic_relay_medium" | "GFX_zz_coil_lattice_medium" | "GFX_zz_sp_prism" | "GFX_P00_zz_sp_turbine")
            .then(|| Sprite { texture: Some("gfx/syn_pin.png".to_owned()), frames: 1 }))
    }
    fn research_folders(&self) -> Result<Vec<ResearchFolder>, String> {
        Ok(vec![
            ResearchFolder { key: "zz_optics_folder".to_owned(), available: Some(true) },
            ResearchFolder { key: "zz_coil_folder".to_owned(), available: Some(true) },
        ])
    }
    fn technology_details(&self, token: &str, _database_index: Option<u32>) -> Result<Option<TechnologyDetails>, String> {
        match token {
            "zz_optic_relay" => Ok(Some(TechnologyDetails {
                name_key: Ok("zz_optic_relay".to_owned()),
                folder: Ok(Some("zz_optics_folder".to_owned())),
                icon: Ok(Some("GFX_zz_optic_relay_medium".to_owned())),
            })),
            "zz_coil_lattice" => Ok(Some(TechnologyDetails {
                name_key: Ok("zz_coil_lattice".to_owned()),
                folder: Ok(Some("zz_coil_folder".to_owned())),
                icon: Ok(Some("GFX_zz_coil_lattice_medium".to_owned())),
            })),
            _ => Ok(None),
        }
    }
    fn doctrine_folders(&self) -> Result<Vec<String>, String> {
        Ok(vec!["zz_land_manual".to_owned(), "zz_air_manual".to_owned()])
    }
    fn doctrine_folder(&self, token: &str) -> Result<Option<DoctrineFolderInfo>, String> {
        match token {
            "zz_land_manual" | "zz_air_manual" => Ok(Some(DoctrineFolderInfo {
                name_key: Ok(Some(token.to_owned())),
                icon: Ok(None),
            })),
            _ => Ok(None),
        }
    }
    fn doctrine_grand(&self, token: &str) -> Result<Option<DoctrineChoice>, String> {
        Ok((token == "zz_grand_spear").then(|| DoctrineChoice {
            name_key: Ok(Some("zz_grand_spear".to_owned())),
            icon: Ok(None),
        }))
    }
    fn doctrine_track_name_key(&self, grand_token: &str, track_ordinal: usize) -> Result<Option<String>, String> {
        if grand_token != "zz_grand_spear" {
            return Ok(None);
        }
        Ok(match track_ordinal {
            0 => Some("zz_track_van".to_owned()),
            1 => Some("zz_track_flank".to_owned()),
            _ => None,
        })
    }
    fn doctrine_sub(&self, token: &str) -> Result<Option<DoctrineSubInfo>, String> {
        Ok((token == "zz_sub_flank").then(|| DoctrineSubInfo {
            choice: DoctrineChoice { name_key: Ok(Some("zz_sub_flank".to_owned())), icon: Ok(None) },
            rewards: Ok(vec![
                DoctrineReward { token: "step_a".to_owned(), name_key: "zz_sub_flank_step_a".to_owned(), threshold_fixed5: Ok(10_000_000) },
                DoctrineReward { token: "step_b".to_owned(), name_key: "zz_sub_flank_step_b".to_owned(), threshold_fixed5: Ok(15_000_000) },
            ]),
        }))
    }
    fn character_info(&self, script_token: &str) -> Result<Option<CharacterInfo>, String> {
        Ok((script_token == "zz_sci_maren").then(|| CharacterInfo {
            name_key: Ok(Some("zz_sci_maren".to_owned())),
            small_portrait: Ok(None),
        }))
    }
    fn special_project(&self, token: &str, tag: Option<&str>) -> Result<Option<SpecialProjectInfo>, String> {
        match token {
            "zz_sp_prism" => Ok(Some(SpecialProjectInfo {
                name_key: "zz_sp_prism".to_owned(),
                specialization: Some("zz_spec_optics".to_owned()),
                specialization_key: Ok(Some("zz_spec_optics".to_owned())),
                icon: Ok(Some("GFX_zz_sp_prism".to_owned())),
            })),
            "zz_sp_turbine" => Ok(Some(SpecialProjectInfo {
                name_key: if tag == Some("P00") { "P00_zz_sp_turbine" } else { "zz_sp_turbine" }.to_owned(),
                specialization: Some("zz_spec_propulsion".to_owned()),
                specialization_key: Ok(Some("zz_spec_propulsion".to_owned())),
                icon: Ok((tag == Some("P00")).then(|| "GFX_P00_zz_sp_turbine".to_owned())),
            })),
            _ => Ok(None),
        }
    }
    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"syn-research-pin-defs");
    }
}

fn synthetic_research_campaign(countries: u32, hours: u32) -> Campaign {
    let inputs_table = TableId::ResearchInputs.index() as u32;
    let mods_table = TableId::ResearchModifiers.index() as u32;
    let tags: Vec<String> = (0..countries).map(|i| format!("R{i:02}")).collect();
    let mut names = Names::default();
    names.insert("zz_optic_relay", "Optic Relay");
    names.insert("zz_coil_lattice", "Coil Lattice");
    names.insert("zz_optics_folder", "Optics");
    names.insert("zz_coil_folder", "Coils");
    let rec = recording(hours, |s, h| {
        let day = (h / 24) as i32;
        snapshot(s, TableId::TagNames, &tags.iter().zip(1..).map(|(t, n)| TagNameRow { number: n, tag: t.as_bytes().to_vec() }).collect::<Vec<_>>());
        snapshot(s, TableId::TagHolders, &tags.iter().zip(0..).map(|(t, i)| holder(t, i + 1, i, 6000 + i)).collect::<Vec<_>>());
        snapshot(s, TableId::CountryLinks, &(0..countries).map(|i| CountryLinkRow { id: 6000 + i, canonical_slot: i }).collect::<Vec<_>>());
        let mut coverage = Vec::new();
        let mut slices = Vec::new();
        let mut inputs = Vec::new();
        let mut assignments = Vec::new();
        let mut modifiers = Vec::new();
        for i in 0..countries {
            if i == countries - 1 {
                continue;
            }
            let owner = 6000 + i;
            coverage.push(ResearchCoverageRow { holder_slot: i, holder_id: owner, member: ResearchCoverageRow::HOLDER, since: 0 });
            coverage.push(ResearchCoverageRow { holder_slot: i, holder_id: owner, member: 0, since: 0 });
            coverage.push(ResearchCoverageRow { holder_slot: i, holder_id: owner, member: 1, since: 0 });
            let read_hour = day * 24;
            slices.push(SliceReadRow { table: inputs_table, owner, sample_hour: read_hour });
            slices.push(SliceReadRow { table: mods_table, owner, sample_hour: read_hour });
            let tech_second = h >= 24 && i % 2 == 0;
            let (handle, token, first_obs) = if tech_second { (33u32, b"zz_coil_lattice".to_vec(), 24) } else { (22u32, b"zz_optic_relay".to_vec(), 0) };
            let progress = (15_000 + i64::from(day) * 20_000 + i64::from(i) * 3_000).min(100_000);
            inputs.push(ResearchInputRow {
                country: owner,
                index: 0,
                technology_handle: handle,
                database_index: Recorded::Value(handle as i32),
                technology_present: 1,
                token: token.clone(),
                progress_raw: progress,
                cost_raw: 100_000,
                cost_scale_raw: 100_000,
                research_speed_raw: 100_000,
                ..Default::default()
            });
            inputs.push(ResearchInputRow {
                country: owner,
                index: 1,
                technology_present: 0,
                banked_days_raw: 500_000 + i64::from(i) * 100_000,
                ..Default::default()
            });
            assignments.push(ResearchAssignmentRow {
                holder_slot: i,
                holder_id: owner,
                index: 0,
                lane: 0,
                technology_handle: handle,
                database_index: handle as i32,
                token,
                first_observed_hour: first_obs,
                started_after_hour: (first_obs > 0).then_some(first_obs - 1),
                outcome: ResearchAssignmentRow::ACTIVE,
                ..Default::default()
            });
            for (ordinal, (kind, raw)) in [
                (ResearchModifierRow::TECHNOLOGY, i64::from(handle)),
                (ResearchModifierRow::YEAR, -4999),
                (ResearchModifierRow::CATEGORY_SPEED, 0),
                (ResearchModifierRow::DESIGN_TEAM, 0),
                (ResearchModifierRow::EXPERIENCE, 0),
                (ResearchModifierRow::LICENSE, 0),
                (ResearchModifierRow::SCIENTIST, 0),
            ]
            .into_iter()
            .enumerate()
            {
                modifiers.push(ResearchModifierRow {
                    country: owner,
                    index: 0,
                    technology_handle: handle,
                    ordinal: ordinal as u32,
                    kind,
                    raw,
                    ..Default::default()
                });
            }
            for (ordinal, (kind, raw)) in [
                (ResearchModifierRow::COUNTRY_SPEED, 15_000),
                (ResearchModifierRow::AHEAD_FACTOR, 200_000),
                (ResearchModifierRow::MINIMUM_SPEED, 10_000),
                (ResearchModifierRow::SHARING_MAXIMUM, 50_000),
                (ResearchModifierRow::SHARING_MULTIPLIER, 100_000),
            ]
            .into_iter()
            .enumerate()
            {
                modifiers.push(ResearchModifierRow {
                    country: owner,
                    index: u32::MAX,
                    ordinal: ordinal as u32,
                    kind,
                    raw,
                    ..Default::default()
                });
            }
            for (at, source_id) in [0u32, 4u32].into_iter().enumerate() {
                modifiers.push(ResearchModifierRow {
                    country: owner,
                    index: u32::MAX,
                    ordinal: 5 + at as u32,
                    kind: ResearchModifierRow::MODIFIER_METADATA,
                    source_id,
                    ..Default::default()
                });
            }
        }
        snapshot(s, TableId::ResearchCoverage, &coverage);
        snapshot(s, TableId::SliceReads, &slices);
        snapshot(s, TableId::ResearchInputs, &inputs);
        snapshot(s, TableId::ResearchAssignments, &assignments);
        snapshot(s, TableId::ResearchModifiers, &modifiers);
    });
    Campaign {
        facts: Facts { names: Arc::new(names), definitions: Arc::new(Definitions::with_source(Arc::new(PinDefs))), ..Facts::default() },
        recording: rec,
        stretches: vec![(0, 0, hours as i32 - 1)],
        span: Span::new(0, hours as i32 - 1).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

fn synthetic_doctrine_campaign(countries: u32, hours: u32) -> Campaign {
    let tags: Vec<String> = (0..countries).map(|i| format!("D{i:02}")).collect();
    let mut names = Names::default();
    names.insert("zz_land_manual", "Field Manual");
    names.insert("zz_grand_spear", "Spearhead Line");
    names.insert("zz_sub_flank", "Flank Drill");
    names.insert("zz_air_manual", "Sky Manual");
    names.insert("zz_track_van", "Vanguard Column");
    names.insert("zz_track_flank", "Flank Wing");
    names.insert("zz_sub_flank_step_a", "Rapid Advance");
    names.insert("zz_sub_flank_step_b", "Deep Pursuit");
    let rec = recording(hours, |s, h| {
        let day = i64::from(h / 24);
        snapshot(s, TableId::TagNames, &tags.iter().zip(1..).map(|(t, n)| TagNameRow { number: n, tag: t.as_bytes().to_vec() }).collect::<Vec<_>>());
        snapshot(s, TableId::TagHolders, &tags.iter().zip(0..).map(|(t, i)| holder(t, i + 1, i, 7000 + i)).collect::<Vec<_>>());
        snapshot(
            s,
            TableId::LexicalTokens,
            &[
                LexicalTokenRow { token: 10, literal: b"zz_land_manual".to_vec() },
                LexicalTokenRow { token: 11, literal: b"zz_grand_spear".to_vec() },
                LexicalTokenRow { token: 12, literal: b"zz_sub_flank".to_vec() },
                LexicalTokenRow { token: 13, literal: b"zz_air_manual".to_vec() },
            ],
        );
        let mut folders = Vec::new();
        let mut tracks = Vec::new();
        for i in 0..countries {
            folders.push(DoctrineFolderRow { slot: i, ordinal: 0, folder: 10, grand_doctrine: Some(11), completed_subdoctrines: Vec::new() });
            folders.push(DoctrineFolderRow { slot: i, ordinal: 1, folder: 13, grand_doctrine: None, completed_subdoctrines: Vec::new() });
            tracks.push(DoctrineTrackRow {
                slot: i,
                folder: 0,
                ordinal: 0,
                sub_doctrine: Some(12),
                rewards: 1 + (day as i32).min(2),
                mastery: 10_000_000 + day * 50_000 + i64::from(i) * 10_000,
                mastery_bank: 0,
                daily_mastery: 40_000,
                effective_daily_mastery: 50_000,
            });
            tracks.push(DoctrineTrackRow {
                slot: i,
                folder: 0,
                ordinal: 1,
                sub_doctrine: None,
                rewards: 0,
                mastery: 0,
                mastery_bank: 2_000_000 + i64::from(i) * 100_000,
                daily_mastery: 0,
                effective_daily_mastery: 0,
            });
        }
        snapshot(s, TableId::DoctrineFolders, &folders);
        snapshot(s, TableId::DoctrineTracks, &tracks);
    });
    Campaign {
        facts: Facts { names: Arc::new(names), definitions: Arc::new(Definitions::with_source(Arc::new(PinDefs))), ..Facts::default() },
        recording: rec,
        stretches: vec![(0, 0, hours as i32 - 1)],
        span: Span::new(0, hours as i32 - 1).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

#[test]
fn research_slots_stored_bytes_and_version_pin() {
    let campaign = synthetic_research_campaign(8, 72);
    let registration = dataset::Registration::Chain(&native_research::slots::DATASET);
    let instance = native_research::slots::SLOTS.instance(native_research::slots::SLOTS.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[24, 48]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[24, 48], 1, "4784 bytes fd20ea20ddeeacce0a03d905b2d64ec0938674656d291b6f86d1fda9922e2b56");
}

#[test]
fn research_folders_stored_bytes_and_version_pin() {
    let campaign = synthetic_research_campaign(8, 72);
    let registration = dataset::Registration::Chain(&native_research::slots::FOLDERS_DATASET);
    let instance = native_research::slots::FOLDERS.instance(native_research::slots::FOLDERS.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[24, 48]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[24, 48], 1, "654 bytes 419eab1e941e04151a945a08fdbca1c729146572f31fa2b74cc7c32c0cc3f5d7");
}

#[test]
fn research_history_stored_bytes_and_version_pin() {
    let campaign = synthetic_research_campaign(8, 72);
    let registration = dataset::Registration::Stream(&native_research::history::DATASET);
    let instance = native_research::history::HISTORY.instance(native_research::history::HISTORY.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[24, 48]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[24, 48], 3, "2635 bytes 2b194a3d39c535dcae2f3907d1e8c1b823779d144b78ec90e376bcd6cb24e9a7");
}

#[test]
fn research_technologies_stored_bytes_and_version_pin() {
    let campaign = synthetic_research_campaign(8, 72);
    let registration = dataset::Registration::Chain(&native_research::history::TECHNOLOGIES_DATASET);
    let instance = native_research::history::TECHNOLOGIES.instance(native_research::history::TECHNOLOGIES.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[24, 48]).unwrap();
    bake::carried::check_dataset(&campaign, registration, &instance, &[24, 48]).unwrap();
    bake::shapes::property(&campaign, registration, &instance, 16).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[24, 48], 1, "1830 bytes bb12fc0a00453720e3c7dc43f8ac857c3ce144799228657c9cfe7debad17be36");
}

#[test]
fn research_doctrine_stored_bytes_and_version_pin() {
    let campaign = synthetic_doctrine_campaign(8, 72);
    let registration = dataset::Registration::Chain(&native_research::doctrine::DATASET);
    let instance = native_research::doctrine::DOCTRINE.instance(native_research::doctrine::DOCTRINE.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[24, 48]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[24, 48], 1, "11682 bytes 015e49044235c6bd33eb7394359562a39d09b8782c9ee2408e7756802a6ad7a1");
}

#[test]
fn research_doctrine_folders_stored_bytes_and_version_pin() {
    let campaign = synthetic_doctrine_campaign(8, 72);
    let registration = dataset::Registration::Chain(&native_research::doctrine::DOCTRINE_FOLDERS_DATASET);
    let instance = native_research::doctrine::DOCTRINE_FOLDERS.instance(native_research::doctrine::DOCTRINE_FOLDERS.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[24, 48]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[24, 48], 1, "648 bytes d91cc95b5fdf1c55250c30c13af78e907aa2dfeaeb3b77b37fb2f7e12d3c92b7");
}

fn synthetic_projects_campaign(countries: u32, hours: u32) -> Campaign {
    let projects_table = TableId::Projects.index() as u32;
    let history_table = TableId::ProjectHistory.index() as u32;
    let tags: Vec<String> = (0..countries).map(|i| format!("P{i:02}")).collect();
    let mut names = Names::default();
    names.insert("zz_sp_prism", "Prism Beam");
    names.insert("P00_zz_sp_turbine", "Qarn Flux Turbine");
    names.insert("zz_sp_turbine", "Flux Turbine");
    names.insert("zz_spec_optics", "Optics Lab");
    names.insert("zz_spec_propulsion", "Propulsion Works");
    names.insert("zz_sci_maren", "Dr. Maren Kolv");
    let rec = recording(hours, |s, h| {
        let hour = h as i32;
        snapshot(s, TableId::TagNames, &tags.iter().zip(1..).map(|(t, n)| TagNameRow { number: n, tag: t.as_bytes().to_vec() }).collect::<Vec<_>>());
        snapshot(s, TableId::TagHolders, &tags.iter().zip(0..).map(|(t, i)| holder(t, i + 1, i, 8000 + i)).collect::<Vec<_>>());
        snapshot(s, TableId::CountryLinks, &(0..countries).map(|i| CountryLinkRow { id: 8000 + i, canonical_slot: i }).collect::<Vec<_>>());
        snapshot(
            s,
            TableId::LexicalTokens,
            &[
                LexicalTokenRow { token: 50, literal: b"zz_sp_prism".to_vec() },
                LexicalTokenRow { token: 51, literal: b"zz_sp_turbine".to_vec() },
            ],
        );
        snapshot(s, TableId::Characters, &[CharacterRow { id: 77, token: b"zz_sci_maren".to_vec(), ..Default::default() }]);
        snapshot(
            s,
            TableId::CharacterPortraits,
            &[CharacterPortraitRow {
                character: 77,
                portraits: vec![CharacterPortrait {
                    category: 4,
                    size: PORTRAIT_LARGE,
                    is_set: 1,
                    kind: 0,
                    identity: b"GFX_zz_sci_maren".to_vec(),
                }],
            }],
        );
        let sci_ref = (u64::from(77u32) << 32) | 73u64;
        let mut slices = Vec::new();
        let mut programs = Vec::new();
        let mut projs = Vec::new();
        let mut hist = Vec::new();
        for i in 0..countries {
            if i == countries - 1 {
                continue;
            }
            let owner = 8000 + i;
            let prog_id = 900 + i;
            let prog_ref = (u64::from(prog_id) << 32) | 83u64;
            slices.push(SliceReadRow { table: projects_table, owner, sample_hour: hour });
            slices.push(SliceReadRow { table: history_table, owner, sample_hour: hour });
            programs.push(ProjectProgramRow { id: prog_id, owner, scientist: sci_ref, ..Default::default() });
            let prism_done = h >= 24;
            projs.push(ProjectRow {
                owner,
                local_id: 1,
                definition_id: 50,
                program_reference: if prism_done { 0 } else { prog_ref },
                started: 1,
                state: ProjectState {
                    current_offset: if prism_done { 0xe8 } else { 0x18 },
                    not_completed: u8::from(!prism_done),
                    prototype_progress: if prism_done { 100 } else { (hour * 4).min(96) },
                    ..Default::default()
                },
                ..Default::default()
            });
            if h >= 12 {
                projs.push(ProjectRow {
                    owner,
                    local_id: 2,
                    definition_id: 51,
                    program_reference: prog_ref,
                    started: 1,
                    state: ProjectState {
                        current_offset: 0x168,
                        not_completed: 1,
                        prototype_progress: 35,
                        ..Default::default()
                    },
                    ..Default::default()
                });
            }
            if prism_done {
                hist.push(ProjectHistoryRow {
                    owner,
                    project: 1,
                    ordinal: 0,
                    prototype_reward_handle: 0x4c17,
                    option_handle: 0x4c17,
                    date: 24,
                    ..Default::default()
                });
            }
        }
        snapshot(s, TableId::SliceReads, &slices);
        snapshot(s, TableId::ProjectPrograms, &programs);
        snapshot(s, TableId::Projects, &projs);
        snapshot(s, TableId::ProjectHistory, &hist);
    });
    Campaign {
        facts: Facts { names: Arc::new(names), definitions: Arc::new(Definitions::with_source(Arc::new(PinDefs))), ..Facts::default() },
        recording: rec,
        stretches: vec![(0, 0, hours as i32 - 1)],
        span: Span::new(0, hours as i32 - 1).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

#[test]
fn research_projects_stored_bytes_and_version_pin() {
    let campaign = synthetic_projects_campaign(8, 48);
    let registration = dataset::Registration::Chain(&native_research::projects::DATASET);
    let instance = native_research::projects::PROJECTS.instance(native_research::projects::PROJECTS.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[16, 32]).unwrap();
    bake::carried::check_dataset(&campaign, registration, &instance, &[16, 32]).unwrap();
    bake::shapes::property(&campaign, registration, &instance, 16).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[16, 32], 1, "7746 bytes 740d05f5c6712aed15c66f60c3bec887b87058611b98fec82b852762ceb61aef");
}

#[test]
fn research_project_history_stored_bytes_and_version_pin() {
    let campaign = synthetic_projects_campaign(8, 48);
    let registration = dataset::Registration::Stream(&native_research::projects::HISTORY_DATASET);
    let instance = native_research::projects::PROJECT_HISTORY.instance(native_research::projects::PROJECT_HISTORY.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[16, 32]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[16, 32], 2, "5984 bytes 9835fb7ea158724b1f8529a27ba3a0c06cf0712ca20adeef7716be89d3a399c0");
}

#[test]
fn research_project_names_stored_bytes_and_version_pin() {
    let campaign = synthetic_projects_campaign(8, 48);
    let registration = dataset::Registration::Chain(&native_research::projects::NAMES_DATASET);
    let instance = native_research::projects::PROJECT_NAMES.instance(native_research::projects::PROJECT_NAMES.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[16, 32]).unwrap();
    bake::carried::check_dataset(&campaign, registration, &instance, &[16, 32]).unwrap();
    bake::shapes::property(&campaign, registration, &instance, 16).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[16, 32], 1, "1186 bytes ba6d5a576cf55b21adc43ab5f4b2c53b14084679a601c7c60206475277ca848e");
}


use replay_capture_spool::spool::Record;
use replay_data::{
    identity::CaptureMode, identity::Identity, identity::Roster, identity::SampleBoundary,
    identity::SessionStart, identity::Verification, rows::CampaignRow, rows::CountryLinkRow,
    rows::CountryRow, rows::TableId, rows::TableRows,
};
use replay_frame::{
    branches::BranchReason, branches::BranchStart, branches::Parentage, frame::DecodedFrame,
    frame::Frame, frame::FrameEncoder, frame::FrameInput, frame::Metrics,
    frame::TableView,
};

pub const CAMPAIGN: &[u8] = b"analytics-test";

pub mod game {
    use engine_executable::executable_tables::{self, Tables};
    use std::sync::OnceLock;

    pub fn executable() -> synthetic_game::Executable {
        use engine_executable::executable_tables::effect_identity::{CONTEXT, SCRIPTED};
        content_reader_script::test_game::executable()
            .words(["language", "force_pow2_textures"])
            .named_effect_class("fixture_context_effect", CONTEXT)
            .named_effect_class("fixture_scripted_effect", SCRIPTED)
    }

    pub fn enter() -> Tables {
        static TABLES: OnceLock<Tables> = OnceLock::new();
        let tables = *TABLES.get_or_init(|| executable().build());
        executable_tables::enter(Some(tables));
        tables
    }

    #[test]
    fn the_content_fixture_can_choose_its_language_and_texture_settings() {
        enter();
        let settings = content_reader_settings::settings::SettingsKeys::read(
            b"language=l_fixture force_pow2_textures=yes",
        );
        assert_eq!(settings.language().as_deref(), Some("l_fixture"));
        assert!(settings.force_pow2_textures());
    }
}

pub fn session(id: u64) -> SessionStart {
    SessionStart {
        id,
        process_id: 1,
        process_start_time: 1,
        qpc_frequency: 10_000_000,
        sample_boundary: SampleBoundary::EndOfHour,
        capture_mode: CaptureMode::Full,
        identity: Identity {
            game_version: "synthetic".into(),
            exe_hash: [1; 32],
            exe_size: 1,
            vanilla_hash: [2; 32],
            dlc: vec![],
            mods: vec![],
            coverage_policy: 1,
            language: "l_english".into(),
            recorder_version: "test".into(),
            collector_hash: [3; 32],
            verification: Verification::Verified {
                launcher: Roster::default(),
                memory: Roster::default(),
            },
        },
    }
}

pub fn source(branch: u64, hour: i32, power: Option<i64>) -> DecodedFrame {
    let mut tables = std::array::from_fn(|_| TableView::Unavailable {
        reason: "outside country fixture".into(),
    });
    tables[TableId::Campaign.index()] =
        TableView::Complete(TableRows::Campaign(vec![CampaignRow {
            id: CAMPAIGN.into(),
            start: Default::default(),
        }]));
    tables[TableId::Countries.index()] =
        TableView::Complete(TableRows::Countries(vec![CountryRow {
            border_land_doctrine_level: replay_data::rows::Recorded::Value(None),
            id: 9001,
            canonical_slot: 7,
            tag: b"GER".to_vec(),
            political_power_raw: power,
            command_power_raw: i64::MAX,
            stability_raw: i64::MIN,
            war_support_raw: 70_001,
            convoys_raw: Some(99_001),
            peace_conference_participant: 0,
            manpower_residual: 0,
        }]));
    tables[TableId::CountryLinks.index()] = TableView::Complete(TableRows::CountryLinks(vec![
        CountryLinkRow {
            id: 11,
            canonical_slot: 7,
        },
        CountryLinkRow {
            id: 9001,
            canonical_slot: 7,
        },
    ]));
    DecodedFrame {
        branch,
        hour,
        tables: tables.map(Into::into),
        metrics: Metrics::default(),
    }
}

pub fn records(branch: u64, frames: Vec<DecodedFrame>) -> Vec<Record> {
    let mut encoder = FrameEncoder::new();
    framed(branch, frames, |frame| encoder.encode_input(frame, false).unwrap())
}

fn framed(branch: u64, frames: Vec<DecodedFrame>, mut frame_of: impl FnMut(FrameInput) -> Frame) -> Vec<Record> {
    let session = session(branch);
    let mode = session.capture_mode;
    let mut out = vec![
        Record::SessionStart(session),
        Record::BranchStart(BranchStart {
            id: branch,
            session: branch,
            loaded_hour: None,
            first_hour: frames[0].hour,
            parent: Parentage::Unknown,
            reason: BranchReason::SessionStart,
        }),
    ];
    out.extend(
        frames
            .into_iter()
            .map(|mut frame| {
                if matches!(&*frame.tables[TableId::ResearchInputs.index()], TableView::Unavailable { reason } if reason == "fixture hourly research") {
                    fixture_research_inputs(&mut frame);
                }
                let mut frame = FrameInput::from(frame);
                frame.scope_to(mode);
                Record::Frame(frame_of(frame))
            }),
    );
    out
}

pub fn fixture_research_inputs(frame: &mut DecodedFrame) {
    use replay_data::{rows::ResearchInputRow, rows::tables};
    let input = (|| {
        let slots = frame.complete::<tables::ResearchSlots>().ok()?;
        let techs = frame.complete::<tables::ResearchTechnologies>().ok()?;
        let definitions = frame.complete::<tables::TechnologyDefinitions>().ok()?;
        slots
            .iter()
            .map(|s| {
                let mut row = ResearchInputRow {
                    database_index: s.database_index,
                    country: s.country,
                    index: s.index,
                    technology_handle: s.technology_handle,
                    technology_present: s.technology_present,
                    research_speed_raw: s.research_speed_raw,
                    banked_days_raw: s.banked_days_raw,
                    applied_days_raw: s.applied_days_raw,
                    ..Default::default()
                };
                if s.technology_present != 0 {
                    let t = techs.iter().find(|t| {
                        t.country == s.country
                            && s.database_index
                                == replay_data::rows::Recorded::Value(t.database_index)
                    })?;
                    row.token = definitions
                        .iter()
                        .find(|d| {
                            s.database_index == replay_data::rows::Recorded::Value(d.database_index)
                        })?
                        .id
                        .clone();
                    row.level = t.level;
                    row.classifier = t.classifier;
                    row.progress_raw = t.progress_raw;
                    row.ahead_reduction_raw = t.ahead_reduction_years_raw;
                }
                Some(row)
            })
            .collect::<Option<Vec<_>>>()
    })();
    *frame.tables[TableId::ResearchInputs.index()] = input.map_or_else(
        || TableView::Unavailable {
            reason: "fixture research unavailable".into(),
        },
        |rows| TableView::Complete(TableRows::ResearchInputs(rows)),
    );
    *frame.tables[TableId::ResearchAppliedBonuses.index()] =
        TableView::Complete(TableRows::ResearchAppliedBonuses(vec![]));
    let mut reads: Vec<_> = frame
        .complete::<tables::ResearchSlots>()
        .map(|slots| slots.iter().map(|slot| slot.country).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .flat_map(|country| {
            [
                TableId::ResearchInputs,
                TableId::ResearchAppliedBonuses,
                TableId::ResearchModifiers,
                TableId::ResearchTechnologies,
            ]
            .map(|table| replay_data::rows::SliceReadRow {
                table: table.index() as u32,
                owner: country,
                sample_hour: frame.hour,
            })
        })
        .collect();
    reads.sort_by_key(|row| (row.table, row.owner));
    reads.dedup();
    *frame.tables[TableId::SliceReads.index()] = TableView::Complete(TableRows::SliceReads(reads));
}

pub fn equipment_types(texts: &[&[u8]]) -> std::io::Result<content_reader_key_names::equipment::Database> {
    let texts: Vec<String> = texts
        .iter()
        .map(|text| String::from_utf8(text.to_vec()).unwrap())
        .collect();
    let paths: Vec<String> = (0..texts.len())
        .map(|i| format!("common/units/equipment/{i:04}.txt"))
        .collect();
    let files: Vec<(&str, &str)> = paths
        .iter()
        .zip(&texts)
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let (database, _) = content_reader_key_names::equipment::fixture::load(&files);
    match &database.lost {
        Some(reason) => Err(std::io::Error::other(reason.clone())),
        None => Ok(database),
    }
}

pub const PRODUCTION_HOUR: i32 = 4 * replay_data::cadence::STAGGER_PERIOD
    + match replay_data::cadence::cadence(TableId::ProductionLines) {
        replay_data::cadence::Cadence::Daily(slot) => slot as i32,
        _ => panic!("production lines have a daily slot"),
    };

pub type LineFixture = (u64, u64, i32, i64);

pub type OutputFixture = (u64, u64, i64, bool, bool);

pub fn production_frame(
    hour: i32,
    read: bool,
    variants: bool,
    germany: u32,
    lines: &[LineFixture],
    output: Option<&[OutputFixture]>,
) -> DecodedFrame {
    use replay_data::{
        rows::CountryAppearanceRow, rows::IndustrialOrganisationRow, rows::LexicalTokenRow,
        rows::OutputPurpose, rows::ProductionLineOutputRow, rows::ProductionLineRow,
        rows::Recorded, rows::ReservedCountryNamingRow, rows::VariantDefinitionRow,
    };
    let mut frame = source(1, hour, Some(1));
    let country = |id, canonical_slot, tag: &[u8]| CountryRow {
        id,
        canonical_slot,
        tag: tag.to_vec(),
        ..Default::default()
    };
    *frame.tables[TableId::Countries.index()] = TableView::Complete(TableRows::Countries(vec![
        country(21, 0, b"ITA"),
        country(germany, 7, b"GER"),
    ]));
    let link = |id, canonical_slot| CountryLinkRow { id, canonical_slot };
    *frame.tables[TableId::CountryLinks.index()] =
        TableView::Complete(TableRows::CountryLinks(vec![
            link(11, 7),
            link(21, 0),
            link(germany, 7),
        ]));
    *frame.tables[TableId::CountryAppearance.index()] =
        TableView::Complete(TableRows::CountryAppearance(vec![CountryAppearanceRow {
            country: 11,
            original_tag_reference: Recorded::Value(Some(0)),
            ..Default::default()
        }]));
    *frame.tables[TableId::ReservedCountryNaming.index()] =
        TableView::Complete(TableRows::ReservedCountryNaming(vec![
            ReservedCountryNamingRow {
                dynamic_tag_boundary: Recorded::Value(Some(50)),
                ..Default::default()
            },
        ]));
    *frame.tables[TableId::LexicalTokens.index()] =
        TableView::Complete(TableRows::LexicalTokens(vec![
            LexicalTokenRow {
                token: 601,
                literal: b"infantry_equipment_1".to_vec(),
            },
            LexicalTokenRow {
                token: 602,
                literal: b"GER_mauser_organization".to_vec(),
            },
        ]));
    let variant = |id, display: &[u8]| VariantDefinitionRow {
        id,
        equipment_token: 601,
        creator_link: 11,
        display_name: display.to_vec(),
        append_variant_name: 1,
        icon_active: 1,
        icon_kind: 1,
        icon: b".".to_vec(),
        ..Default::default()
    };
    *frame.tables[TableId::VariantDefinitions.index()] =
        TableView::Complete(TableRows::VariantDefinitions(vec![
            variant(70, b""),
            variant(71, b"Gewehr 98"),
        ]));
    let line =
        |&(handle, variant, active_factories, efficiency_raw): &LineFixture| ProductionLineRow {
            handle,
            country: 11,
            kind: 0,
            variant,
            mio: 79,
            active_factories,
            requested_factories: active_factories + 1,
            max_factories: 150,
            cost_raw: 50_000,
            speed_raw: 310_000,
            efficiency_raw,
            amount: -1,
            ..Default::default()
        };
    let mut rows: Vec<_> = lines.iter().map(line).collect();
    rows.push(ProductionLineRow {
        handle: 999,
        country: 21,
        variant: 70,
        cost_raw: 50_000,
        ..Default::default()
    });
    rows.sort_unstable_by_key(|row| row.handle);
    *frame.tables[TableId::ProductionLines.index()] =
        TableView::Complete(TableRows::ProductionLines(rows));
    *frame.tables[TableId::IndustrialOrganisations.index()] =
        TableView::Complete(TableRows::IndustrialOrganisations(vec![
            IndustrialOrganisationRow {
                organisation: 79,
                country: 11,
                owner: 11,
                token: 602,
                ..Default::default()
            },
        ]));
    *frame.tables[TableId::ProductionLineOutput.index()] = match output {
        Some(output) => TableView::Complete(TableRows::ProductionLineOutput(
            output
                .iter()
                .enumerate()
                .map(
                    |(ordinal, &(line, variant, units, exact, ended))| ProductionLineOutputRow {
                        line,
                        ordinal: ordinal as u32,
                        country: 11,
                        variant,
                        mio: 79,
                        units,
                        since_hour: PRODUCTION_HOUR,
                        observed_since_creation: line != 5,
                        ended,
                        exact,
                        purpose: Recorded::Value(OutputPurpose::New.raw()),
                        ..Default::default()
                    },
                )
                .collect(),
        )),
        None => TableView::Unavailable {
            reason: "a tick went unobserved".into(),
        },
    };
    frame.metrics.table_ns[TableId::Countries.index()] = 1;
    if read {
        frame.metrics.table_ns[TableId::Stockpiles.index()] = 1;
    }
    if variants {
        frame.metrics.table_ns[TableId::VariantModules.index()] = 1;
    }
    frame
}


pub use dashboard_core::test_fixtures::*;
use replay_capture_spool::spool::Record;
use replay_frame::frame::DecodedFrame;

pub fn declare_languages(root: &std::path::Path) {
    let list = root.join("localisation/languages.yml");
    if !list.exists() {
        std::fs::create_dir_all(list.parent().unwrap()).unwrap();
        std::fs::write(
            list,
            "\u{feff}l_english:\n l_english: \"English\"\nl_french:\n l_english: \"French\"\n",
        )
        .unwrap();
    }
}

fn recorded_tables() -> engine_executable::executable_tables::Tables {
    use engine_executable::executable_tables::Tables;
    static TABLES: std::sync::OnceLock<Tables> = std::sync::OnceLock::new();
    TABLES.get_or_init(|| game::executable().executable(b"test").build())
}

pub fn content_identity(
    root: &std::path::Path,
) -> (
    crate::products::ContentOptions,
    replay_data::identity::Identity,
) {
    content_identity_with_tables(root, recorded_tables())
}

pub fn content_identity_with_tables(
    root: &std::path::Path,
    tables: engine_executable::executable_tables::Tables,
) -> (
    crate::products::ContentOptions,
    replay_data::identity::Identity,
) {
    let options = crate::products::ContentOptions {
        options: content_reader_layers::ResolveOptions {
            game_dir: root.to_owned(),
            user_dir: root.join("user"),
            cache_dir: root.join("cache"),
        },
        allow_unverified: true,
    };
    std::fs::create_dir_all(root.join("dlc")).unwrap();
    declare_languages(root);
    let gathered = content_reader_layers::gather(&content_reader_layers::GatherOptions {
        game_dir: options.options.game_dir.clone(),
        user_dir: options.options.user_dir.clone(),
        cache_dir: options.options.cache_dir.clone(),
        dlc_order: Some(Vec::new()),
    })
    .unwrap();
    let executable = tables.identity();
    let identity = gathered
        .identity(
            "test".into(),
            executable.sha256,
            executable.size,
            "test".into(),
            [1; 32],
        )
        .unwrap();
    (options, identity)
}

fn write_native_with_facts(
    path: &std::path::Path,
    options: &crate::products::ContentOptions,
    identity: &replay_data::identity::Identity,
    campaign: &[u8],
    segments: &[Vec<Record>],
    tables: engine_executable::executable_tables::Tables,
) {
    let pack = facts_pack(options, identity, tables);
    replay::campaign::fixtures::record(path, recorder_derive::writers(), campaign, segments).unwrap();
    replay::campaign::live::revise(path, None, Some(&pack), true).unwrap();
}

fn record_native_with_facts(
    path: &std::path::Path,
    options: &crate::products::ContentOptions,
    identity: &replay_data::identity::Identity,
    campaign: &[u8],
    segments: &[Vec<Record>],
    tables: engine_executable::executable_tables::Tables,
) {
    let pack = facts_pack(options, identity, tables);
    replay::campaign::fixtures::record_with_facts(path, recorder_derive::writers(), campaign, segments, pack).unwrap();
}

fn facts_pack(
    options: &crate::products::ContentOptions,
    identity: &replay_data::identity::Identity,
    tables: engine_executable::executable_tables::Tables,
) -> Vec<u8> {
    let gathered = content_reader_layers::gather(&content_reader_layers::GatherOptions {
        game_dir: options.options.game_dir.clone(),
        user_dir: options.options.user_dir.clone(),
        cache_dir: options.options.cache_dir.clone(),
        dlc_order: Some(Vec::new()),
    })
    .unwrap();
    let (pack, _) = content_reader_layers::content::facts::write(
        &content_reader_layers::content::facts::Source {
            layers: &gathered.layers,
            withheld: Default::default(),
            loaded: Default::default(),
        },
        identity,
        Ok(engine_executable::executable_tables::recorded::encode(tables)),
        &options.options.cache_dir,
        &|| false,
        content_reader_key_names::equipment_facts::gather,
    )
    .unwrap();
    pack
}

pub fn game_folder(
    root: &std::path::Path,
    files: &[(&str, &str)],
) -> (
    crate::products::ContentOptions,
    replay_data::identity::Identity,
) {
    std::fs::create_dir_all(root.join("user")).unwrap();
    for (path, text) in [
        ("hoi4.exe", "test"),
        ("user/settings.txt", "language=l_english force_pow2_textures=no"),
        ("user/dlc_load.json", r#"{"enabled_mods":[],"disabled_dlcs":[]}"#),
    ]
    .iter()
    .chain(files)
    {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    content_identity(root)
}

#[derive(Clone, Copy, Debug)]
pub struct NamedCountry {
    pub slot: u32,
    pub id: u32,
    pub tag: &'static str,
    pub name_tag: &'static str,
    pub colour: [f32; 3],
    pub group: &'static str,
    pub military: i64,
}

pub fn named_frame(hour: i32, countries: &[NamedCountry]) -> DecodedFrame {
    use replay_data::rows::{
        AutonomyRow, CountryAppearanceRow, CountryFactoriesRow, PoliticalPartyRow, PoliticsRow, Recorded,
        ReservedCountryNamingRow, TableId,
    };
    use replay_frame::frame::TableView;
    let mut frame = source(1, hour, None);
    let mut put = |table: TableId, rows: replay_data::rows::TableRows| frame.tables[table.index()] = TableView::Complete(rows).into();
    put(
        TableId::Countries,
        replay_data::rows::TableRows::Countries(
            countries
                .iter()
                .map(|country| replay_data::rows::CountryRow {
                    border_land_doctrine_level: Recorded::Value(None),
                    id: country.id,
                    canonical_slot: country.slot,
                    tag: country.tag.as_bytes().to_vec(),
                    ..Default::default()
                })
                .collect(),
        ),
    );
    put(
        TableId::CountryLinks,
        replay_data::rows::TableRows::CountryLinks(countries.iter().map(|country| replay_data::rows::CountryLinkRow { id: country.id, canonical_slot: country.slot }).collect()),
    );
    put(
        TableId::CountryAppearance,
        replay_data::rows::TableRows::CountryAppearance(
            countries
                .iter()
                .map(|country| CountryAppearanceRow {
                    country: country.id,
                    red: country.colour[0].to_bits(),
                    green: country.colour[1].to_bits(),
                    blue: country.colour[2].to_bits(),
                    name_tag: country.name_tag.as_bytes().to_vec(),
                    original_tag: Recorded::Value(None),
                    original_tag_reference: Recorded::Value(Some(0)),
                    ..Default::default()
                })
                .collect(),
        ),
    );
    put(
        TableId::Politics,
        replay_data::rows::TableRows::Politics(countries.iter().map(|country| PoliticsRow { country: country.id, ruling_party: Some(1), ..Default::default() }).collect()),
    );
    put(
        TableId::PoliticalParties,
        replay_data::rows::TableRows::PoliticalParties(
            countries.iter().map(|country| PoliticalPartyRow { country: country.id, id: 1, is_ruling: 1, token: country.group.as_bytes().to_vec(), ..Default::default() }).collect(),
        ),
    );
    put(TableId::Autonomy, replay_data::rows::TableRows::Autonomy(Vec::<AutonomyRow>::new()));
    put(TableId::ReservedCountryNaming, replay_data::rows::TableRows::ReservedCountryNaming(vec![ReservedCountryNamingRow::default()]));
    put(
        TableId::CountryFactories,
        replay_data::rows::TableRows::CountryFactories(
            countries.iter().map(|country| CountryFactoriesRow { country: country.id, military_total_raw: country.military * 100_000, ..Default::default() }).collect(),
        ),
    );
    frame
}

pub fn designs_frame(hour: i32, tokens: &[(u32, &str)], designs: &[(u64, u32, &str, &str)]) -> DecodedFrame {
    use replay_data::rows::{LexicalTokenRow, TableId, TableRows, VariantDefinitionRow};
    use replay_frame::frame::TableView;
    let mut frame = source(1, hour, Some(1));
    let tokens = tokens.iter().map(|&(token, literal)| LexicalTokenRow { token, literal: literal.as_bytes().to_vec() }).collect();
    let designs = designs
        .iter()
        .map(|&(id, equipment_token, model, name)| VariantDefinitionRow { id, equipment_token, explicit_entity: model.as_bytes().to_vec(), display_name: name.as_bytes().to_vec(), ..Default::default() })
        .collect();
    frame.tables[TableId::LexicalTokens.index()] = TableView::Complete(TableRows::LexicalTokens(tokens)).into();
    frame.tables[TableId::VariantDefinitions.index()] = TableView::Complete(TableRows::VariantDefinitions(designs)).into();
    frame
}

pub fn native_recording_with_facts(root: &std::path::Path, files: &[(&str, &str)]) -> std::path::PathBuf {
    native_recording_with_facts_frames(root, files, vec![source(1, 100, Some(1))])
}

pub fn native_recording_with_facts_frames(root: &std::path::Path, files: &[(&str, &str)], frames: Vec<DecodedFrame>) -> std::path::PathBuf {
    let (options, identity) = game_folder(root, files);
    let mut input = records(1, frames);
    let Record::SessionStart(session) = &mut input[0] else {
        unreachable!("a recording starts with its session")
    };
    session.identity = identity.clone();
    let path = root.join("native.battleplan");
    write_native_with_facts(&path, &options, &identity, CAMPAIGN, &[input], recorded_tables());
    path
}

pub fn fixture_recording(path: &std::path::Path, campaign: &[u8], hours: i32) {
    fixture_sessions_as(path, campaign, &[(0..hours, 0)], "", &|_, _| {}, Written::Native, &[], &[], false);
}

pub fn fixture_loads(path: &std::path::Path, campaign: &[u8], sessions: &[(std::ops::Range<i32>, i64)]) {
    fixture_loads_with(path, campaign, sessions, &|_, _| {});
}

pub fn fixture_loads_with(path: &std::path::Path, campaign: &[u8], sessions: &[(std::ops::Range<i32>, i64)], extra: &dyn Fn(i32, &mut DecodedFrame)) {
    fixture_loads_with_files(path, campaign, sessions, &[], extra);
}

pub fn fixture_loads_with_files(path: &std::path::Path, campaign: &[u8], sessions: &[(std::ops::Range<i32>, i64)], files: &[(&str, &str)], extra: &dyn Fn(i32, &mut DecodedFrame)) {
    fixture_sessions_as(path, campaign, sessions, "", extra, Written::Native, files, &[], true);
}

pub const LEADERS_HOURS: i32 = 72;
pub const LEADERS_LOAD: i32 = 24;
pub const LEADERS_GAP: (i32, i32) = (20, 23);
pub const LEADERS_LOADED: [(std::ops::Range<i32>, i64); 2] = [(0..40, 0), (LEADERS_LOAD..LEADERS_HOURS, 1)];
pub const LEADERS_GAPPED: [(std::ops::Range<i32>, i64); 2] = [(0..LEADERS_GAP.0, 0), (LEADERS_GAP.1 + 1..LEADERS_HOURS, 1)];
pub const LEADER_REFERENCE: u32 = 7;

pub fn leader_handle(id: u32) -> u64 {
    (u64::from(id) << 32) | u64::from(LEADER_REFERENCE)
}

pub fn fixture_leaders_recording(path: &std::path::Path, campaign: &[u8], sessions: &[(std::ops::Range<i32>, i64)]) {
    use replay_data::rows::{CharacterRow, ClockRow, FleetRow, LexicalTokenRow, OrdersGroupRow, Recorded, TableId, TableRows, UnitLeaderRow, UnitLeaderTraitExperienceRow, UnitLeaderTraitRow};
    use replay_frame::frame::TableView;
    const KIND_ARMY: u8 = 1;
    const KIND_NAVY: u8 = 2;
    const TRAIT_LIST_TRAINING: u8 = 0;
    let names = " ZZ_char_one:0 \"Varo Quill\"
 ZZ_char_two:0 \"Tarn Vale\"
 ZZ_char_three:0 \"Ossa Brine\"
 ztrait_alpha:0 \"Alpha Knack\"
 ztrait_gamma:0 \"Gamma Craft\"
";
    let extra = |hour: i32, frame: &mut DecodedFrame| {
        let lift = match &*frame.tables[TableId::CountryFactories.index()] {
            TableView::Complete(TableRows::CountryFactories(rows)) => rows.iter().find(|row| row.country == 701).map_or(0, |row| row.military_total_raw / 100_000 - 5 - i64::from(hour / 24)),
            _ => 0,
        };
        let leader = |id: u32, owner: u32, kind: u8, category: i32, character: u32, skill: i32, experience: i64| UnitLeaderRow {
            id,
            reference_type: LEADER_REFERENCE,
            owner,
            kind,
            category,
            character_id: character,
            skill_valid: 1,
            skill_level: skill,
            components: [4, 3, 2, 1],
            experience,
            visible_state: Recorded::Value(Some(UnitLeaderRow::NO_ROLE)),
            ..Default::default()
        };
        let promoted = leader(1, 701, KIND_ARMY, if hour >= 40 { 0 } else { 1 }, 10, if hour >= 30 { 4 } else { 3 }, i64::from(hour) * 1_000_000);
        let gapped = leader(2, 701, KIND_ARMY, 1, 11, 2, 5_000_000);
        let loaded = leader(3, 801, KIND_NAVY, 2, 12, 5, (20 + lift * 7) * 1_000_000);
        let group = |handle: u64, id: u32, army_group: bool, name: &str| OrdersGroupRow { handle, leader: leader_handle(id), is_army_group: u8::from(army_group), name: Recorded::Value(Some(name.as_bytes().to_vec())), ..Default::default() };
        let mut groups = vec![group(500, 1, hour >= 40, "First Zed Army")];
        if (4..12).contains(&hour) {
            groups.push(group(502, 2, false, "Second Zed Army"));
        }
        if (16..60).contains(&hour) {
            groups.push(group(503, 2, false, "Third Zed Army"));
        }
        let fleet_leader = (lift > 0 && hour >= LEADERS_LOAD + 6).then(|| leader_handle(3));
        let fleets = vec![FleetRow { id: 800, owner: 801, leader: Recorded::Value(fleet_leader), name: Recorded::Value(Some(b"Northern Bex Fleet".to_vec())), ..Default::default() }];
        let mut traits = vec![UnitLeaderTraitRow { leader_reference: leader_handle(1), ordinal: 0, token: b"ztrait_alpha".to_vec(), ..Default::default() }];
        if hour >= 30 {
            traits.push(UnitLeaderTraitRow { leader_reference: leader_handle(1), ordinal: 1, token: b"ztrait_gamma".to_vec(), ..Default::default() });
        }
        let rows = [
            (TableId::UnitLeaders, TableRows::UnitLeaders(vec![promoted, gapped, loaded])),
            (TableId::Characters, TableRows::Characters([(10, "ZZ_char_one"), (11, "ZZ_char_two"), (12, "ZZ_char_three")].map(|(id, token)| CharacterRow { id, token: token.as_bytes().to_vec(), ..Default::default() }).to_vec())),
            (TableId::CharacterPortraits, TableRows::CharacterPortraits(Vec::new())),
            (TableId::UnitLeaderTraits, TableRows::UnitLeaderTraits(traits)),
            (
                TableId::UnitLeaderTraitExperience,
                TableRows::UnitLeaderTraitExperience(vec![UnitLeaderTraitExperienceRow { leader_reference: leader_handle(1), list: TRAIT_LIST_TRAINING, ordinal: 0, token_id: 103, definition_ordinal: 0, experience: i64::from(hour) * 100_000 }]),
            ),
            (TableId::OrdersGroups, TableRows::OrdersGroups(groups)),
            (TableId::Clock, TableRows::Clock(vec![ClockRow { hour, unit: Some(hour), ..Default::default() }])),
            (TableId::Fleets, TableRows::Fleets(fleets)),
            (
                TableId::LexicalTokens,
                TableRows::LexicalTokens(vec![
                    LexicalTokenRow { token: 10, literal: b"zz_walkers".to_vec() },
                    LexicalTokenRow { token: 101, literal: b"ztrait_alpha".to_vec() },
                    LexicalTokenRow { token: 103, literal: b"ztrait_gamma".to_vec() },
                ]),
            ),
        ];
        for (table, rows) in rows {
            frame.tables[table.index()] = TableView::Complete(rows).into();
        }
    };
    fixture_sessions_as(path, campaign, sessions, names, &extra, Written::Recorded, &[], &[], true);
}

enum Written<'a> {
    Native,
    Recorded,
    CompactedWhileOpen { opened_after: usize, opened: &'a mut dyn FnMut(), compactions: &'a mut Vec<replay::campaign::live::Compaction> },
}

pub fn fixture_recording_compacted_while_open(path: &std::path::Path, campaign: &[u8], hours: i32, opened_after: usize, opened: &mut dyn FnMut()) -> Vec<replay::campaign::live::Compaction> {
    let mut compactions = Vec::new();
    fixture_sessions_as(path, campaign, &[(0..hours, 0)], "", &|_, _| {}, Written::CompactedWhileOpen { opened_after, opened, compactions: &mut compactions }, &[], &[], false);
    compactions
}

pub const DETAILS_HOURS: i32 = 72;

pub fn fixture_details_recording(path: &std::path::Path, campaign: &[u8]) {
    use replay_data::rows::{
        DoctrineFolderRow, DoctrineTrackRow, LexicalTokenRow, ProductionLineRow, ResearchAppliedBonusRow, ResearchInputRow, ResearchModifierRow as M, SliceReadRow, TableId, TableRows,
    };
    use replay_frame::frame::TableView;
    let names = " zz_land_manual:0 \"Field Manual\"\n zz_grand_spear:0 \"Spearhead Line\"\n zz_sub_flank:0 \"Flank Drill\"\n zz_optic_relay:0 \"Optic Relay\"\n";
    let extra = |hour: i32, frame: &mut DecodedFrame| {
        let day = i64::from(hour / 24);
        let mut put = |table: TableId, rows: TableRows| {
            frame.tables[table.index()] = TableView::Complete(rows).into();
        };
        put(
            TableId::LexicalTokens,
            TableRows::LexicalTokens(vec![
                LexicalTokenRow { token: 10, literal: b"zz_walkers".to_vec() },
                LexicalTokenRow { token: 20, literal: b"zz_land_manual".to_vec() },
                LexicalTokenRow { token: 21, literal: b"zz_grand_spear".to_vec() },
                LexicalTokenRow { token: 22, literal: b"zz_sub_flank".to_vec() },
            ]),
        );
        put(TableId::DoctrineFolders, TableRows::DoctrineFolders(vec![DoctrineFolderRow { slot: 7, ordinal: 0, folder: 20, grand_doctrine: Some(21), completed_subdoctrines: Vec::new() }]));
        put(
            TableId::DoctrineTracks,
            TableRows::DoctrineTracks(vec![DoctrineTrackRow {
                slot: 7,
                folder: 0,
                ordinal: 0,
                sub_doctrine: Some(22),
                rewards: i32::try_from(day.min(2)).unwrap_or(0),
                mastery: 12_500_000 + i64::from(hour) * 1_000,
                mastery_bank: 100_000,
                daily_mastery: 45_000,
                effective_daily_mastery: 55_000,
            }]),
        );
        let sampled = hour - hour % 24;
        let read = |table: TableId| SliceReadRow { table: table.index() as u32, owner: 701, sample_hour: sampled };
        let mut reads = vec![read(TableId::ResearchInputs), read(TableId::ResearchModifiers), read(TableId::ResearchAppliedBonuses)];
        reads.sort_by_key(|row| row.table);
        put(TableId::SliceReads, TableRows::SliceReads(reads));
        put(
            TableId::ResearchInputs,
            TableRows::ResearchInputs(vec![ResearchInputRow {
                country: 701,
                index: 0,
                technology_handle: 22,
                database_index: replay_data::rows::Recorded::Value(22),
                technology_present: 1,
                token: b"zz_optic_relay".to_vec(),
                progress_raw: 40_000 + day * 5_000,
                cost_raw: 100_000,
                cost_scale_raw: 100_000,
                research_speed_raw: 120_000,
                banked_days_raw: 200_000,
                applied_days_raw: 100_000,
                speed_bonus_raw: 50_000,
                bonus_count: 1,
                ..Default::default()
            }]),
        );
        put(
            TableId::ResearchAppliedBonuses,
            TableRows::ResearchAppliedBonuses(vec![ResearchAppliedBonusRow {
                country: 701,
                index: 0,
                ordinal: 0,
                technology_handle: 22,
                id: 7,
                resolved: 1,
                name: b"zz_bonus_prism".to_vec(),
                ahead_reduction_raw: 100_000,
                speed_bonus_raw: 50_000,
                cost_reduction_raw: Some(25_000),
            }]),
        );
        put(
            TableId::ResearchModifiers,
            TableRows::ResearchModifiers(vec![
                M { country: 701, index: 0, technology_handle: 22, ordinal: 0, kind: M::TECHNOLOGY, raw: 22, ..Default::default() },
                M { country: 701, index: 0, technology_handle: 22, ordinal: 1, kind: M::YEAR, raw: -4999, ..Default::default() },
                M { country: 701, index: 0, technology_handle: 22, ordinal: 2, kind: M::CATEGORY_SPEED, raw: 15_000, ..Default::default() },
                M { country: 701, index: u32::MAX, ordinal: 0, kind: M::COUNTRY_SPEED, raw: 20_000, ..Default::default() },
                M { country: 701, index: u32::MAX, ordinal: 1, kind: M::AHEAD_FACTOR, raw: 200_000, ..Default::default() },
                M { country: 701, index: u32::MAX, ordinal: 2, kind: M::MINIMUM_SPEED, raw: 10_000, ..Default::default() },
            ]),
        );
        put(
            TableId::ProductionLines,
            TableRows::ProductionLines(vec![ProductionLineRow {
                handle: 9001,
                country: 701,
                variant: 5001,
                active_factories: 2 + i32::try_from(day).unwrap_or(0),
                requested_factories: 3,
                max_factories: 15,
                cost_raw: 50_000,
                speed_raw: 1_250_000,
                efficiency_raw: 16_384 * 100,
                ..Default::default()
            }]),
        );
    };
    fixture_sessions_as(path, campaign, &[(0..DETAILS_HOURS, 0)], names, &extra, Written::Native, &[], &[], false);
}

pub const FUEL_HOURS: i32 = 72;
pub const FUEL_DIVISION_RATES: [i64; 2] = [100_000, -10_000];
pub const FUEL_TASK_FORCE_RATE: i64 = 50_000;
pub const FUEL_READ_TABLES: [replay_data::rows::TableId; 4] = [
    replay_data::rows::TableId::CountryFuel,
    replay_data::rows::TableId::CountryFuelConsumers,
    replay_data::rows::TableId::FuelAwardRecipients,
    replay_data::rows::TableId::FuelDemandParts,
];

pub fn fuel_read_at(hour: i32) -> i32 {
    (0..=hour).rev().find(|&at| at == 0 || replay_data::cadence::is_refresh(FUEL_READ_TABLES[0], at)).unwrap_or(0)
}

pub fn fixture_fuel_recording(path: &std::path::Path, campaign: &[u8]) {
    use replay_data::rows::{
        CountryFuelConsumerRow, CountryFuelRow, FuelAwardDay, FuelAwardDayHour, FuelAwardRecipientRow, FuelDemandHour, FuelDemandPart, FuelDemandPartRow, FuelDemandRead, FuelDemandUnit, Recorded, TableId, TableRows,
    };
    use replay_frame::frame::TableView;
    let names = " FUEL_DAILY_GAIN_BASE:0 \"Base gain $NUM$\"
 TOPBAR_ARMY:0 \"Land forces\"
 zz_first_army:0 \"First Army\"
";
    let extra = |hour: i32, frame: &mut DecodedFrame| {
        let read = fuel_read_at(hour);
        if read == hour {
            for table in FUEL_READ_TABLES {
                frame.metrics.table_ns[table.index()] = 1;
            }
        }
        let day = i64::from(read / 24);
        let mut put = |table: TableId, rows: TableRows| {
            frame.tables[table.index()] = TableView::Complete(rows).into();
        };
        let unit = |reference: u64, rate: i64| FuelDemandUnit { reference, rate_raw: Some(rate), ..Default::default() };
        let divisions = FUEL_DIVISION_RATES.iter().zip(0_u32..).map(|(&rate, position)| FuelDemandPartRow { country: 701, kind: 0, ident: 20 + u64::from(position), occurrence: 0, position, part: FuelDemandPart::Division(unit(20 + u64::from(position), rate)) });
        let task_force = FuelDemandPartRow { country: 701, kind: 3, ident: 30, occurrence: 0, position: 0, part: FuelDemandPart::TaskForce(unit(30, FUEL_TASK_FORCE_RATE)) };
        put(TableId::FuelDemandParts, TableRows::FuelDemandParts(divisions.chain([task_force]).collect()));
        let demand = Recorded::Value(FuelDemandRead { hour: FuelDemandHour::Stamped(read), ..Default::default() });
        let applied = FuelAwardDay {
            continuity_start_hour: Some(0),
            last_hour: FuelAwardDayHour::Stamped(read),
            gains_raw: [100_000 + day * 1_000, 60_000, 40_000, 0],
            own_gain_raw: 200_000 + day * 1_000,
            own_gain_quantity_raw: 65_536 + day * 327,
            transfers_raw: [8_192, 4_096, 4_096, 16_384],
            consumed_raw: 98_304,
            received_raw: [150_000, 50_000, 0],
            ..Default::default()
        };
        put(TableId::CountryFuel, TableRows::CountryFuel(vec![CountryFuelRow { country: 701, current_raw: 32_768 * (50 + day), maximum_raw: 32_768 * 200, award_day: applied.into(), demand, ..Default::default() }]));
        put(
            TableId::FuelAwardRecipients,
            TableRows::FuelAwardRecipients(vec![
                FuelAwardRecipientRow { country: 701, kind: 0, reference: 5, name_present: true, name: b"zz_first_army".to_vec(), amount_raw: 100_000, ..Default::default() },
                FuelAwardRecipientRow { country: 701, kind: 0, reference: 6, name_present: true, name: b"zz_raw_army".to_vec(), amount_raw: 50_000, ..Default::default() },
                FuelAwardRecipientRow { country: 701, kind: 1, reference: 9, name_present: false, amount_raw: 50_000, ..Default::default() },
            ]),
        );
        put(
            TableId::CountryFuelConsumers,
            TableRows::CountryFuelConsumers(vec![
                CountryFuelConsumerRow { country: 701, index: 0, priority: 0, requested_raw: 200_000, received_raw: 150_000 },
                CountryFuelConsumerRow { country: 701, index: 1, priority: 0, requested_raw: 50_000, received_raw: 50_000 },
                CountryFuelConsumerRow { country: 701, index: 2, priority: 0, requested_raw: 0, received_raw: 0 },
            ]),
        );
    };
    fixture_sessions_as(path, campaign, &[(0..FUEL_HOURS, 0)], names, &extra, Written::Native, &[], &[], false);
}

pub const STABILITY_HOURS: i32 = 48;
pub const STABILITY_SLICE: i32 = 6;
pub const STABILITY_COUNTRIES: [(u32, i32); 2] = [(701, 0), (801, 3)];
pub const STABILITY_NAMES: &str = " zz_spirit_calm:0 \"Calm Minds\"
 zz_adv_saved:0 \"Ada Vane\"
 zz_ideology_calm:0 \"Calm Way\"
";

pub fn stability_read_at(offset: i32, hour: i32) -> i32 {
    (0..=hour).rev().find(|&at| at == 0 || at % STABILITY_SLICE == offset).unwrap_or(0)
}

pub fn stability_inputs(country: u32, read: i32) -> (replay_data::rows::CountryStabilityInputRow, Vec<replay_data::rows::CountryStabilityLineRow>) {
    use replay_data::rows::{CountryStabilityInputRow, CountryStabilityLineRow as L};
    let step = i64::from(read / STABILITY_SLICE);
    let line = |at: u32, key: u32, kind: u8, identity: &[u8], identity_id: u32, value: i64, text: &[u8]| L { country, line: at, key, kind, identity: identity.to_vec(), identity_id, secondary: 0, value, text: text.to_vec() };
    let (base, max, lines, remainder, war_line) = match country {
        701 => (
            30_000 + step * 500,
            100_000,
            vec![
                line(0, 0, L::IDEA, b"zz_spirit_calm", 0, 10_000 + step * 100, b""),
                line(1, 0, L::IDEA, b"zz_law_drill", 0, -4_500, b""),
                line(2, 0, L::ADVISOR, b"zz_adv_token", 7, 4_000, b""),
                line(3, 0, L::UNPAIRED, b"", 0, 3_000, b"Mystery bonus"),
                line(4, 0, L::COUNTRY_LEADER, b"", 8, 1_500, b""),
                line(5, 0, L::IDEOLOGY, b"zz_ideology_calm", 0, 500, b""),
                line(6, 5, L::STATIC, b"zz_static_mod", 0, 2_000, b""),
            ],
            1_000,
            2_000,
        ),
        _ => (40_000, 50_000, vec![line(0, 0, L::UNPAIRED, b"", 0, 20_000, b"Calm streets")], 0, 0),
    };
    let factor = lines.iter().filter(|line| line.key == 0).map(|line| line.value).sum::<i64>() + remainder;
    let row = CountryStabilityInputRow {
        country,
        stability_raw: base,
        war_support_raw: 20_000,
        max_stability: max,
        max_war_support: 100_000,
        stability_factor: Some(factor),
        party_popularity_stability_factor: Some(0),
        war_stability_factor: Some(0),
        offensive_war_stability_factor: Some(0),
        defensive_war_stability_factor: Some(0),
        war_support_factor: Some(war_line),
        stability_weekly: Some(0),
        war_support_weekly: Some(0),
        keys: (0..10).collect(),
        ..Default::default()
    };
    (row, lines)
}

pub fn fixture_stability_recording(path: &std::path::Path, campaign: &[u8]) {
    use replay_data::rows::{CharacterRow, LexicalTokenRow, SliceReadRow, TableId, TableRows};
    use replay_frame::frame::TableView;
    let extra = |hour: i32, frame: &mut DecodedFrame| {
        let mut inputs = Vec::new();
        let mut lines = Vec::new();
        let mut reads = Vec::new();
        for (country, offset) in STABILITY_COUNTRIES {
            let read = stability_read_at(offset, hour);
            if read == hour {
                for table in [TableId::CountryStabilityInputs, TableId::CountryStabilityLines] {
                    frame.metrics.table_ns[table.index()] = 1;
                }
            }
            let (row, held) = stability_inputs(country, read);
            inputs.push(row);
            lines.extend(held);
            for table in [TableId::CountryStabilityInputs, TableId::CountryStabilityLines] {
                reads.push(SliceReadRow { table: table.index() as u32, owner: country, sample_hour: read });
            }
        }
        reads.sort_by_key(|row| (row.table, row.owner));
        let mut put = |table: TableId, rows: TableRows| {
            frame.tables[table.index()] = TableView::Complete(rows).into();
        };
        put(TableId::CountryStabilityInputs, TableRows::CountryStabilityInputs(inputs));
        put(TableId::CountryStabilityLines, TableRows::CountryStabilityLines(lines));
        put(TableId::SliceReads, TableRows::SliceReads(reads));
        put(
            TableId::Characters,
            TableRows::Characters(vec![
                CharacterRow { id: 7, country: 701, name_token_id: 30, token: b"zz_adv_saved".to_vec(), ..Default::default() },
                CharacterRow { id: 8, country: 701, name_token_id: 31, ..Default::default() },
            ]),
        );
        put(
            TableId::LexicalTokens,
            TableRows::LexicalTokens(vec![
                LexicalTokenRow { token: 10, literal: b"zz_walkers".to_vec() },
                LexicalTokenRow { token: 30, literal: b"zz_adv_script".to_vec() },
                LexicalTokenRow { token: 31, literal: b"zz_leader_script".to_vec() },
            ]),
        );
    };
    fixture_sessions_as(path, campaign, &[(0..STABILITY_HOURS, 0)], STABILITY_NAMES, &extra, Written::Native, &[], &[], false);
}

pub const NAVY_HOURS: i32 = 48;
pub const NAVY_HOURLY: [replay_data::rows::TableId; 17] = {
    use replay_data::rows::TableId as T;
    [
        T::NavalRepairCountries,
        T::Fleets,
        T::NavalRepairFleets,
        T::TaskForces,
        T::TaskForceCounterInputs,
        T::Ships,
        T::ShipModels,
        T::NavalRepairTaskForces,
        T::NavalRepairChildren,
        T::NavalTaskForceComposition,
        T::NavalBases,
        T::NavalRepairBases,
        T::NavalRepairQueue,
        T::NavalRefitShips,
        T::NavalRefitProgress,
        T::ProvinceNames,
        T::Provinces,
    ]
};
pub const NAVY_NAMES: &str = " NAVY_REPAIR_POLICY_1:0 \"Repair at threshold\"
 NAVY_DOCKYARD_REPAIR_POLICY_1:0 \"Normal priority\"
 zz_comp_screen:0 \"Screening Line\"
 zz_port_zed:0 \"Port Zed\"
 zz_destroyer:0 \"Destroyer Line\"
";
pub const NAVY_UNITS: (&str, &str) = ("common/units/zz_xships.txt", "sub_units = {\n\tzz_destroyer = {\n\t\tgroup = zz_foot\n\t}\n}\n");
pub const NAVY_DESTROYER_INDEX: i32 = 2;
pub const NAVY_COMPOSITION_TOKEN: u32 = 40;
pub const NAVY_TASK_FORCES: [u64; 3] = [(1 << 32) | 21, (2 << 32) | 22, (3 << 32) | 23];
pub const NAVY_FLEETS: [u64; 2] = [(1 << 32) | 11, (2 << 32) | 12];
pub const NAVY_SHIPS: [u64; 4] = [(1 << 32) | 31, (2 << 32) | 32, (3 << 32) | 33, (4 << 32) | 34];
pub const NAVY_LINE: u64 = (7 << 32) | 9101;
pub const NAVY_PORTS: [u32; 2] = [5001, 6001];
pub const NAVY_VARIANTS: [u64; 2] = [5101, 5102];

pub fn navy_read_at(table: replay_data::rows::TableId, hour: i32) -> i32 {
    (0..=hour).rev().find(|&at| at == 0 || replay_data::cadence::is_refresh(table, at)).unwrap_or(0)
}

pub struct NavyInputs {
    pub budgets: Vec<replay_data::rows::NavalRepairCountryRow>,
    pub fleets: Vec<replay_data::rows::FleetRow>,
    pub fleet_settings: Vec<replay_data::rows::NavalRepairFleetRow>,
    pub task_forces: Vec<replay_data::rows::TaskForceRow>,
    pub task_names: Vec<replay_data::rows::TaskForceCounterInputRow>,
    pub ships: Vec<replay_data::rows::ShipRow>,
    pub models: Vec<replay_data::rows::ShipModelRow>,
    pub settings: Vec<replay_data::rows::NavalRepairTaskForceRow>,
    pub children: Vec<replay_data::rows::NavalRepairChildRow>,
    pub composition: Vec<replay_data::rows::NavalTaskForceCompositionRow>,
    pub bases: Vec<replay_data::rows::NavalBaseRow>,
    pub repairs: Vec<replay_data::rows::NavalRepairBaseRow>,
    pub queue: Vec<replay_data::rows::NavalRepairQueueRow>,
    pub refit_ships: Vec<replay_data::rows::NavalRefitShipRow>,
    pub refit_progress: Vec<replay_data::rows::NavalRefitProgressRow>,
    pub lines: Vec<replay_data::rows::ProductionLineRow>,
    pub variants: Vec<replay_data::rows::VariantDefinitionRow>,
    pub province_names: Vec<replay_data::rows::ProvinceNameRow>,
}

pub fn navy_inputs(hour: i32) -> NavyInputs {
    use replay_data::rows::{
        FleetRow, NavalBaseRow, NavalRefitProgressRow, NavalRefitShipRow, NavalRepairBaseRow, NavalRepairChildRow, NavalRepairCountryRow, NavalRepairFleetRow, NavalRepairQueueRow, NavalRepairTaskForceRow, NavalTaskForceCompositionRow,
        ProductionLineRow, ProvinceNameRow, Recorded, ShipCounterInputs, ShipModelRow, ShipRow, TableId, TaskForceCounterInputRow, TaskForceRow, VariantDefinitionRow,
    };
    let [t1, t2, t3] = NAVY_TASK_FORCES;
    let [f1, f2] = NAVY_FLEETS;
    let [s1, s2, s3, s4] = NAVY_SHIPS;
    let [zed, bex] = NAVY_PORTS;
    let named = |name: &[u8]| Recorded::Value(Some(name.to_vec()));
    let line_read = navy_read_at(TableId::ProductionLines, hour);
    let unselected = engine_executable::fixed_tokens::FixedToken::Unselected.id();
    let chosen = if hour >= 24 { NAVY_COMPOSITION_TOKEN } else { unselected };
    let ship = |id: u64, task_force: u64, strength: i64, name: Recorded<Option<Vec<u8>>>| ShipRow { id, task_force, strength, name, ..Default::default() };
    let model = |ship: u64, maximum: i64| ShipModelRow { ship, variant: NAVY_VARIANTS[0], counter: Some(ShipCounterInputs { maximum_strength: maximum, ..Default::default() }), ..Default::default() };
    let variant = |id: u64, name: &[u8]| VariantDefinitionRow { id, display_name: name.to_vec(), ..Default::default() };
    NavyInputs {
        budgets: vec![NavalRepairCountryRow { country: 701, max_factories_for_repair: 4, max_allowed_dockyards_to_repair: 10, num_used_dockyards: 2 + hour / 12 }],
        fleets: vec![
            FleetRow { id: f1, owner: 701, home_base: zed, name: named(b"Home Fleet"), ..Default::default() },
            FleetRow { id: f2, owner: 801, home_base: bex, name: named(b"zz_fleet_raw"), ..Default::default() },
        ],
        fleet_settings: vec![NavalRepairFleetRow { fleet: f1, automated_homebase: u8::from(hour / 6 % 2 == 1) }],
        task_forces: vec![
            TaskForceRow { id: t1, fleet: f1, roster_owner: 701, ..Default::default() },
            TaskForceRow { id: t2, fleet: f1, roster_owner: 701, ..Default::default() },
            TaskForceRow { id: t3, fleet: f2, roster_owner: 801, ..Default::default() },
        ],
        task_names: vec![
            TaskForceCounterInputRow { task_force: t1, name: named(b"First Squadron"), ..Default::default() },
            TaskForceCounterInputRow { task_force: t2, name: named(b"Detached Group"), ..Default::default() },
            TaskForceCounterInputRow { task_force: t3, name: Recorded::Value(None), ..Default::default() },
        ],
        ships: vec![
            ship(s1, t1, 8_000_000, named(b"Zed Dauntless")),
            ship(s2, if hour >= 30 { t2 } else { t1 }, 6_000_000, named(b"Zed Swift")),
            ship(s3, t2, 3_750_000 + i64::from(hour) * 1_000, named(b"Zed Mender")),
            ship(s4, t3, 9_000_000, named(b"Bex Sentry")),
        ],
        models: vec![model(s1, 9_000_000), model(s2, 9_000_000), model(s3, 5_000_000), model(s4, 9_500_000)],
        settings: vec![
            NavalRepairTaskForceRow { task_force: t1, repair_mode: 1, repair_split: 1, repair_target: zed, auto_reinforcement: u8::from(hour >= 24), refit_variant: NAVY_VARIANTS[0], refit_after_repair: 0, composition_token: chosen, merge_after_repair: 0 },
            NavalRepairTaskForceRow { task_force: t2, repair_mode: 2, repair_split: 0, repair_target: 0, auto_reinforcement: 0, refit_variant: 0, refit_after_repair: NAVY_VARIANTS[1], composition_token: unselected, merge_after_repair: t1 },
        ],
        children: vec![NavalRepairChildRow { task_force: t1, ordinal: 0, child: t2 }],
        composition: vec![
            NavalTaskForceCompositionRow { task_force: t1, kind: 0, ordinal: 0, sub_unit: NAVY_DESTROYER_INDEX, role: 1, definition: 0, amount: 4 },
            NavalTaskForceCompositionRow { task_force: t1, kind: 1, ordinal: 0, sub_unit: game_model::naval_management::ANY_CLASS, role: 0, definition: 2, amount: 2 + hour / 24 },
        ],
        bases: vec![NavalBaseRow { province: zed, country: 701, ..Default::default() }, NavalBaseRow { province: bex, country: 801, ..Default::default() }],
        repairs: vec![NavalRepairBaseRow { province: zed, priority: 1, allocated_dockyards: 3 }],
        queue: vec![NavalRepairQueueRow { province: zed, ordinal: 0, ship: s3 }],
        refit_ships: vec![NavalRefitShipRow { ship: s1, line: NAVY_LINE }],
        refit_progress: vec![NavalRefitProgressRow { line: NAVY_LINE, progress_raw: 1_000_000 + i64::from(hour) * 10_000 }],
        lines: vec![ProductionLineRow { handle: NAVY_LINE, country: 701, variant: NAVY_VARIANTS[1], active_factories: 2 + line_read / 24, cost_raw: 9_000_000, ..Default::default() }],
        variants: vec![variant(NAVY_VARIANTS[0], b"Zed Class"), variant(NAVY_VARIANTS[1], b"Zed Refit")],
        province_names: vec![ProvinceNameRow { province: zed, name: b"zz_port_zed".to_vec() }, ProvinceNameRow { province: bex, name: b"Bex Harbour".to_vec() }],
    }
}

pub fn fixture_navy_recording(path: &std::path::Path, campaign: &[u8]) {
    use replay_data::rows::{LexicalTokenRow, ProvinceRow, TableId, TableRows};
    use replay_frame::frame::TableView;
    let extra = |hour: i32, frame: &mut DecodedFrame| {
        for table in NAVY_HOURLY {
            frame.metrics.table_ns[table.index()] = 1;
        }
        for table in [TableId::ProductionLines, TableId::VariantDefinitions, TableId::LexicalTokens] {
            if navy_read_at(table, hour) == hour {
                frame.metrics.table_ns[table.index()] = 1;
            }
        }
        let read = navy_inputs(hour);
        let lines = navy_inputs(navy_read_at(TableId::ProductionLines, hour)).lines;
        let variants = navy_inputs(navy_read_at(TableId::VariantDefinitions, hour)).variants;
        let mut put = |table: TableId, rows: TableRows| {
            frame.tables[table.index()] = TableView::Complete(rows).into();
        };
        put(TableId::NavalRepairCountries, TableRows::NavalRepairCountries(read.budgets));
        put(TableId::Fleets, TableRows::Fleets(read.fleets));
        put(TableId::NavalRepairFleets, TableRows::NavalRepairFleets(read.fleet_settings));
        put(TableId::TaskForces, TableRows::TaskForces(read.task_forces));
        put(TableId::TaskForceCounterInputs, TableRows::TaskForceCounterInputs(read.task_names));
        put(TableId::Ships, TableRows::Ships(read.ships));
        put(TableId::ShipModels, TableRows::ShipModels(read.models));
        put(TableId::NavalRepairTaskForces, TableRows::NavalRepairTaskForces(read.settings));
        put(TableId::NavalRepairChildren, TableRows::NavalRepairChildren(read.children));
        put(TableId::NavalTaskForceComposition, TableRows::NavalTaskForceComposition(read.composition));
        put(TableId::NavalBases, TableRows::NavalBases(read.bases));
        put(TableId::NavalRepairBases, TableRows::NavalRepairBases(read.repairs));
        put(TableId::NavalRepairQueue, TableRows::NavalRepairQueue(read.queue));
        put(TableId::NavalRefitShips, TableRows::NavalRefitShips(read.refit_ships));
        put(TableId::NavalRefitProgress, TableRows::NavalRefitProgress(read.refit_progress));
        put(TableId::ProductionLines, TableRows::ProductionLines(lines));
        put(TableId::VariantDefinitions, TableRows::VariantDefinitions(variants));
        put(TableId::ProvinceNames, TableRows::ProvinceNames(read.province_names));
        put(TableId::Provinces, TableRows::Provinces(NAVY_PORTS.iter().map(|&id| ProvinceRow { id, ..Default::default() }).collect()));
        put(
            TableId::LexicalTokens,
            TableRows::LexicalTokens(vec![
                LexicalTokenRow { token: 10, literal: b"zz_walkers".to_vec() },
                LexicalTokenRow { token: NAVY_COMPOSITION_TOKEN, literal: b"zz_comp_screen".to_vec() },
                LexicalTokenRow { token: engine_executable::fixed_tokens::FixedToken::Unselected.id(), literal: b"undefined".to_vec() },
            ]),
        );
    };
    fixture_sessions_as(path, campaign, &[(0..NAVY_HOURS, 0)], NAVY_NAMES, &extra, Written::Native, &[NAVY_UNITS], &[], false);
}

pub const PROJECTS_HOURS: i32 = 48;
pub const PROJECT_CONTENT: &str = "zz_project={unique_prototype_rewards={zz_reward={narrative={name=zz_reward_name} option={token=zz_first narrative={name=zz_first_name} iteration_output={country_effects={add_political_power=1}}} option={token=zz_second}}}}";
pub const SCIENTIST_FILE: &str = "common/characters/zz_scientists.txt";
pub const SCIENTIST_CONTENT: &str = "characters={\n\tzz_ada={\n\t\tscientist={\n\t\t\tvisible={ always=no }\n\t\t}\n\t}\n}\n";
pub const PROJECT_CHOICE_READ: i32 = 5;
pub const PROJECT_FACILITY: [(u32, u32, u32, i64); 8] = [
    (replay_data::rows::facility_operand::BUILDING, 0, 0, 90_000),
    (replay_data::rows::facility_operand::SUPPLY, 0, 0, 150_000),
    (replay_data::rows::facility_operand::RESOURCES, 0, 0, 100_000),
    (replay_data::rows::facility_operand::SKILL, 0, 0, 120_000),
    (replay_data::rows::facility_operand::COUNTRY, 0, 3, 110_000),
    (replay_data::rows::facility_operand::STATE, 0, 0, 100_000),
    (replay_data::rows::facility_operand::TRAIT, 34, 0, 105_000),
    (replay_data::rows::facility_operand::TECHNOLOGY, 0, 0, 50_000),
];

pub fn fixture_projects_recording(path: &std::path::Path, campaign: &[u8]) {
    use replay_data::rows::{
        CharacterRoleTraitRow, CharacterRow, CountryFactoriesRow, LexicalTokenRow, ModifierDefinitionRow, ProjectBreakthroughRow, ProjectFacilityOperand, ProjectHistoryRow, ProjectProgramRow, ProjectRow,
        ProjectRuntime, ProjectScientistAssignment, ProjectVariable, ProjectVariableStore, Recorded, ScientistDailyRow, ScientistRow, ScientistSkillRow, ScientistTemplateOrigin, SliceReadRow, TableId,
        TableRows, facility_operand,
    };
    use replay_frame::frame::TableView;
    let names = " zz_project:0 \"Zed Prism\"
 zz_reward_name:0 \"Lens Choice\"
 zz_first_name:0 \"Wide Lens\"
 zz_spec_optics:0 \"Optics\"
 zz_sci_name:0 \"Ada Quill\"
 zz_optic_relay:0 \"Optic Relay\"
 zz_mod_push:0 \"Research Push\"
 POLITICS_ADD_POLITICAL_POWER:0 \"$VAL|1$\"
 SPECIAL_PROJECT_REWARDS_HEADER_TEXT:0 \"Outputs\"
";
    let template_line = content_reader_key_names::characters::parse_scientist_visibility_templates(SCIENTIST_CONTENT.as_bytes()).ok().and_then(|templates| templates.first().map(|template| template.line)).unwrap_or_default();
    let extra = |hour: i32, frame: &mut DecodedFrame| {
        let day = hour / 24;
        let mut put = |table: TableId, rows: TableRows| {
            frame.tables[table.index()] = TableView::Complete(rows).into();
        };
        put(
            TableId::LexicalTokens,
            TableRows::LexicalTokens(
                [(30, "zz_project"), (31, "zz_reward"), (32, "zz_first"), (33, "zz_spec_optics"), (34, "zz_trait_keen"), (35, "zz_sci_name"), (engine_executable::fixed_tokens::FixedToken::Unselected.id(), "undefined")]
                    .into_iter()
                    .map(|(token, literal)| LexicalTokenRow { token, literal: literal.as_bytes().to_vec() })
                    .collect(),
            ),
        );
        let mut project = ProjectRow { owner: 701, local_id: 1, definition_id: 30, program_reference: 5 << 32 | 83, started: 1, completed: 0, ..Default::default() };
        project.state.current_offset = 0x18;
        project.state.not_completed = 1;
        project.state.prototype_progress = 40 + day;
        project.state.iterations = 1;
        project.runtime = Recorded::Value(ProjectRuntime {
            pending_known: true,
            pending_reward: Some(31),
            pending_ordinal: Some(0),
            variables: Some(std::sync::Arc::new(ProjectVariableStore {
                seed: 77,
                entries: vec![ProjectVariable { name: b"zz_var".to_vec(), value_raw: 250_000 }],
            })),
        });
        put(TableId::Projects, TableRows::Projects(vec![project]));
        let choice = |ordinal: u32, reward: u32, option: u32, date: i32| ProjectHistoryRow { owner: 701, project: 1, ordinal, prototype_reward_handle: reward, option_handle: option, date, ..Default::default() };
        let marker = engine_executable::fixed_tokens::FixedToken::Unselected.id();
        put(TableId::ProjectHistory, TableRows::ProjectHistory(vec![choice(0, 31, 32, 2), choice(1, marker, marker, 3), choice(2, 31, 32, PROJECT_CHOICE_READ)]));
        put(TableId::ModifierDefinitions, TableRows::ModifierDefinitions(vec![ModifierDefinitionRow { index: 3, name_key: b"zz_mod_push".to_vec(), ..Default::default() }]));
        let scientist = 900u64 << 32 | 73;
        let facility = PROJECT_FACILITY
            .iter()
            .map(|&(kind, token, key, raw)| ProjectFacilityOperand { kind, token, key, raw, scientist: if matches!(kind, facility_operand::SKILL | facility_operand::TRAIT) { scientist } else { 0 }, ..Default::default() })
            .collect();
        put(
            TableId::ProjectPrograms,
            TableRows::ProjectPrograms(vec![ProjectProgramRow {
                id: 5,
                owner: 701,
                province: 42,
                active_project: Some(1),
                scientist,
                assignments: Recorded::Value(Some(vec![ProjectScientistAssignment { scientist, target: 10, current: 4, timed: 1 }])),
                facility: Recorded::Value(Some(facility)),
                ..Default::default()
            }]),
        );
        put(TableId::Scientists, TableRows::Scientists(vec![ScientistRow { character: 900, country: 701, ordinal: 0, trait_count: 1, skill_count: 1, active: Recorded::Value(Some(1)) }]));
        put(TableId::ScientistSkills, TableRows::ScientistSkills(vec![ScientistSkillRow { character: 900, ordinal: 0, token: 33, level: 2, experience_raw: 1_250_000 }]));
        put(
            TableId::ScientistDaily,
            TableRows::ScientistDaily(vec![ScientistDailyRow {
                character: 900,
                country: 701,
                injury_days: Recorded::Value(Some(3)),
                template_visibility: Recorded::Value(Some(1)),
                template_origin: Recorded::Value(Some(ScientistTemplateOrigin { file: SCIENTIST_FILE.as_bytes().to_vec(), line: template_line })),
            }]),
        );
        put(TableId::CharacterRoleTraits, TableRows::CharacterRoleTraits(vec![CharacterRoleTraitRow { character: 900, kind: CharacterRoleTraitRow::SCIENTIST, role: 0, tokens: vec![34], definitions: Vec::new() }]));
        put(TableId::Characters, TableRows::Characters(vec![CharacterRow { id: 900, country: 701, name_token_id: 35, ..Default::default() }]));
        put(TableId::ProjectBreakthroughs, TableRows::ProjectBreakthroughs(vec![ProjectBreakthroughRow { owner: 701, specialization: 33, points: 25_000 }]));
        put(
            TableId::CountryFactories,
            TableRows::CountryFactories(vec![CountryFactoriesRow {
                country: 701,
                military_total_raw: 1_200_000,
                military_controlled_raw: 1_000_000,
                military_owned_raw: 1_100_000,
                military_damaged_raw: 200_000,
                military_unavailable: 1,
                military_from_subjects: 3,
                military_to_others: 1,
                naval_total_raw: 400_000,
                naval_controlled_raw: 400_000,
                naval_owned_raw: 400_000,
                civilian_total_raw: 2_000_000,
                civilian_controlled_raw: 1_900_000,
                civilian_owned_raw: 2_000_000,
                civilian_damaged_raw: 100_000,
                civilian_unavailable: 10,
                civilian_trade_exports: 2,
                consumer_goods: 5,
                contract_payments: 1,
                special_projects: 2,
                trade_imports: 1,
                ..Default::default()
            }]),
        );
        let sampled = if (PROJECT_CHOICE_READ..24).contains(&hour) { PROJECT_CHOICE_READ } else { hour - hour % 24 };
        let mut reads: Vec<SliceReadRow> = [TableId::Projects, TableId::ProjectHistory].into_iter().map(|table| SliceReadRow { table: table.index() as u32, owner: 701, sample_hour: sampled }).collect();
        reads.sort_by_key(|row| row.table);
        put(TableId::SliceReads, TableRows::SliceReads(reads));
    };
    let content = [("common/special_projects/projects/zz_projects.txt", PROJECT_CONTENT), (SCIENTIST_FILE, SCIENTIST_CONTENT), ("common/defines/zz_defines.lua", "NDefines={NGame={MAX_SCRIPTED_LOC_RECURSION=23}}")];
    fixture_sessions_as(path, campaign, &[(0..PROJECTS_HOURS, 0)], names, &extra, Written::Native, &content, &[], false);
}

pub fn fixture_forked_recording(path: &std::path::Path, campaign: &[u8], hours: i32, reload: i32, lift: i64) {
    fixture_loads(path, campaign, &[(0..hours, 0), (reload..hours, lift)]);
}

pub fn fixture_faction_recording(path: &std::path::Path, campaign: &[u8], hours: i32, dissolves: i32) {
    use replay_data::rows::{FactionGoalEntryRow, FactionMemberRow, FactionRow, LexicalTokenRow, TableId, TableRows};
    use replay_frame::frame::TableView;
    fixture_sessions(path, campaign, &[(0..hours, 0)], "", &|hour, frame| {
        let standing = hour < dissolves;
        let mut factions = vec![FactionRow { id: 1, name: b"Zenith Accord".to_vec(), ..Default::default() }];
        let mut members = vec![FactionMemberRow { country: 701, faction: 1, ordinal: 0 }];
        let goal = |faction, token, progress_raw| FactionGoalEntryRow { faction, kind: 0, ordinal: 0, token: Some(token), status: 0, progress_raw, active_sections: Vec::new(), date: 0, slots: 0 };
        let mut goals = vec![goal(1, 20, 40_000)];
        if standing {
            factions.push(FactionRow { id: 2, name: b"Bexmark Compact".to_vec(), ..Default::default() });
            members.push(FactionMemberRow { country: 801, faction: 2, ordinal: 0 });
            goals.push(goal(2, 21, 65_000));
        }
        let tokens = vec![LexicalTokenRow { token: 10, literal: b"zz_walkers".to_vec() }, LexicalTokenRow { token: 20, literal: b"zz_goal_roads".to_vec() }, LexicalTokenRow { token: 21, literal: b"zz_goal_ports".to_vec() }];
        for (table, rows) in [(TableId::Factions, TableRows::Factions(factions)), (TableId::FactionMembers, TableRows::FactionMembers(members)), (TableId::FactionGoalEntries, TableRows::FactionGoalEntries(goals)), (TableId::LexicalTokens, TableRows::LexicalTokens(tokens))] {
            frame.tables[table.index()] = TableView::Complete(rows).into();
        }
    });
}

pub struct Army {
    pub tag: &'static str,
    pub name: &'static str,
    pub divisions: u32,
}

pub fn fixture_army_recording(path: &std::path::Path, campaign: &[u8], hours: i32, armies: &[Army]) {
    use replay_data::rows::{CountryFactoriesRow, CountryGameScoreInputRow, DivisionLandInputsRow, DivisionManpowerContributor, DivisionRow, SubjectRow, TableId, TableRows};
    use replay_frame::frame::TableView;
    let names: String = armies.iter().map(|army| format!(" {}:0 \"{}\"\n", army.tag, army.name)).collect();
    let id = |at: usize| 2_001 + u32::try_from(at).unwrap();
    let countries: Vec<NamedCountry> = armies
        .iter()
        .enumerate()
        .map(|(at, army)| {
            let shade = (at % 8) as f32 / 8.0;
            NamedCountry { slot: 20 + u32::try_from(at).unwrap(), id: id(at), tag: army.tag, name_tag: "", colour: [shade, 0.5, 1.0 - shade], group: if at % 2 == 0 { "zeal" } else { "calm" }, military: 3 }
        })
        .collect();
    let mut divisions = Vec::new();
    for (at, army) in armies.iter().enumerate() {
        for _ in 0..army.divisions {
            divisions.push((u64::try_from(divisions.len()).unwrap() + 1, id(at)));
        }
    }
    fixture_sessions(path, campaign, &[(0..hours, 0)], &names, &|hour, frame| {
        let named = named_frame(hour, &countries);
        for table in [TableId::Countries, TableId::CountryLinks, TableId::CountryAppearance, TableId::Politics, TableId::PoliticalParties] {
            frame.tables[table.index()] = named.tables[table.index()].clone();
        }
        let rows = [
            (TableId::CountryFactories, TableRows::CountryFactories(countries.iter().map(|country| CountryFactoriesRow { country: country.id, military_total_raw: 300_000, civilian_total_raw: 400_000, ..Default::default() }).collect())),
            (TableId::Divisions, TableRows::Divisions(divisions.iter().map(|&(division, owner)| DivisionRow { id: division, roster_owner: owner, logical_owner: owner, expeditionary_owner: 0, template: 7, hit_points: 100_000, ..Default::default() }).collect())),
            (TableId::DivisionLandInputs, TableRows::DivisionLandInputs(divisions.iter().map(|&(division, owner)| DivisionLandInputsRow { division, manpower: vec![DivisionManpowerContributor { country: owner, amount: 1000 }], ..Default::default() }).collect())),
            (TableId::CountryGameScoreInputs, TableRows::CountryGameScoreInputs(countries.iter().map(|country| CountryGameScoreInputRow { country: country.id, army_count: Some(1), navy_count: Some(0), land_count: Some(1), air_state: CountryGameScoreInputRow::AIR_ABSENT, ..Default::default() }).collect())),
            (TableId::Subjects, TableRows::Subjects(Vec::<SubjectRow>::new())),
        ];
        for (table, rows) in rows {
            frame.tables[table.index()] = TableView::Complete(rows).into();
        }
    });
}

fn fixture_sessions(path: &std::path::Path, campaign: &[u8], sessions: &[(std::ops::Range<i32>, i64)], names: &str, extra: &dyn Fn(i32, &mut DecodedFrame)) {
    fixture_sessions_as(path, campaign, sessions, names, extra, Written::Native, &[], &[], false);
}

fn fixture_sessions_as(path: &std::path::Path, campaign: &[u8], sessions: &[(std::ops::Range<i32>, i64)], names: &str, extra: &dyn Fn(i32, &mut DecodedFrame), written: Written, more: &[(&str, &str)], mod_files: &[(&str, &str)], loads: bool) {
    use replay_data::rows::{
        AirBaseRegistrationRow, AirWingGameScoreStatsRow, CampaignRow, CountryFactoriesRow,
        CountryGameScoreInputRow, DivisionLandInputsRow, DivisionManpowerContributor, DivisionRow,
        DivisionTemplateIconRow, GameScoreMultiplierRow, LexicalTokenRow, SubjectRow, TableId,
        TableRows, TemplateSubunit,
    };
    use replay_frame::frame::TableView;

    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    game::enter();
    let root = Cleanup(std::env::temp_dir().join(format!("battleplan-synth-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir_all(&root.0).unwrap();
    let localisation = format!("\u{feff}l_english:\n ZZA:0 \"Zedland\"\n ZZB:0 \"Bexmark\"\n zz_foot:0 \"Striders\"\n zz_arms_works:0 \"Arms Works\"\n zz_slipway:0 \"Slipway\"\n zz_mill:0 \"Mill\"\n{names}");
    let files = [
        (
            "localisation/english/zz_l_english.yml",
            localisation.as_str(),
        ),
        (
            "common/units/zz_walkers.txt",
            "sub_units = {\n\tzz_walkers = {\n\t\tgroup = zz_foot\n\t}\n}\n",
        ),
        (
            "common/buildings/zz_factories.txt",
            "buildings = {\n\tzz_arms_works = { military_production = 1 }\n\tzz_slipway = { naval_production = 1 }\n\tzz_mill = { general_production = 1 }\n}\n",
        ),
    ];
    let mod_folder = root.0.join("mods").join("zz");
    let descriptor = format!("name=\"zz\"\npath=\"{}\"\n", mod_folder.display().to_string().replace('\\', "/"));
    let mod_paths: Vec<String> = mod_files.iter().map(|(path, _)| format!("mods/zz/{path}")).collect();
    let mut files: Vec<(&str, &str)> = files.iter().chain(more).copied().collect();
    if !mod_files.is_empty() {
        files.push(("user/mod/zz.mod", &descriptor));
        files.push(("user/dlc_load.json", r#"{"enabled_mods":["mod/zz.mod"],"disabled_dlcs":[]}"#));
        files.extend(mod_paths.iter().map(String::as_str).zip(mod_files.iter().map(|&(_, text)| text)));
    }
    let (options, mut identity) = game_folder(&root.0, &files);
    identity.verification = replay_data::identity::Verification::Verified {
        launcher: identity.roster(),
        memory: identity.roster(),
    };
    let session_frames = |hours: std::ops::Range<i32>, lift: i64| -> Vec<DecodedFrame> { hours
        .map(|hour| {
            let step = i64::from(hour / 24) + lift;
            let zza = NamedCountry {
                slot: 7,
                id: 701,
                tag: "ZZA",
                name_tag: "",
                colour: [0.25, 0.5, 0.75],
                group: "zeal",
                military: 5 + step,
            };
            let zzb = NamedCountry {
                slot: 8,
                id: 801,
                tag: "ZZB",
                name_tag: "",
                colour: [0.75, 0.35, 0.25],
                group: "calm",
                military: 3 + step,
            };
            let mut frame = named_frame(hour, &[zza, zzb]);
            let mut put = |table: TableId, rows: TableRows| {
                frame.tables[table.index()] = TableView::Complete(rows).into();
            };
            put(TableId::Campaign, TableRows::Campaign(vec![CampaignRow { id: campaign.to_vec(), start: Default::default() }]));
            put(
                TableId::CountryFactories,
                TableRows::CountryFactories(vec![
                    CountryFactoriesRow {
                        country: 701,
                        military_total_raw: (5 + step) * 100_000,
                        civilian_total_raw: 7 * 100_000,
                        naval_total_raw: 2 * 100_000,
                        ..Default::default()
                    },
                    CountryFactoriesRow {
                        country: 801,
                        military_total_raw: (3 + step) * 100_000,
                        civilian_total_raw: 4 * 100_000,
                        naval_total_raw: 100_000,
                        ..Default::default()
                    },
                ]),
            );
            put(
                TableId::LexicalTokens,
                TableRows::LexicalTokens(vec![LexicalTokenRow {
                    token: 10,
                    literal: b"zz_walkers".to_vec(),
                }]),
            );
            put(
                TableId::DivisionTemplateIcons,
                TableRows::DivisionTemplateIcons(vec![DivisionTemplateIconRow {
                    template: 7,
                    subunits: vec![TemplateSubunit {
                        token: 10,
                        local: 0,
                        count: 6 + i32::from(hour > 0),
                    }],
                    ..Default::default()
                }]),
            );
            put(
                TableId::Divisions,
                TableRows::Divisions(vec![
                    DivisionRow {
                        id: 1,
                        roster_owner: 701,
                        logical_owner: 701,
                        expeditionary_owner: 0,
                        template: 7,
                        hit_points: 100_000,
                        ..Default::default()
                    },
                    DivisionRow {
                        id: 2,
                        roster_owner: 801,
                        logical_owner: 801,
                        expeditionary_owner: 0,
                        template: 7,
                        hit_points: 100_000,
                        ..Default::default()
                    },
                ]),
            );
            put(
                TableId::DivisionLandInputs,
                TableRows::DivisionLandInputs(vec![
                    DivisionLandInputsRow {
                        division: 1,
                        manpower: vec![DivisionManpowerContributor { country: 701, amount: 1000 }],
                        ..Default::default()
                    },
                    DivisionLandInputsRow {
                        division: 2,
                        manpower: vec![DivisionManpowerContributor { country: 801, amount: 1000 }],
                        ..Default::default()
                    },
                ]),
            );
            put(
                TableId::GameScoreMultipliers,
                TableRows::GameScoreMultipliers(vec![GameScoreMultiplierRow {
                    total_raw: Some(100_000),
                    army_raw: Some(100_000),
                    navy_raw: Some(100_000),
                    air_raw: Some(100_000),
                    industry_raw: Some(100_000),
                    land_raw: Some(100_000),
                    ..Default::default()
                }]),
            );
            put(
                TableId::CountryGameScoreInputs,
                TableRows::CountryGameScoreInputs(vec![
                    CountryGameScoreInputRow {
                        country: 701,
                        army_count: Some(12 + hour / 24),
                        navy_count: Some(0),
                        land_count: Some(8),
                        air_state: CountryGameScoreInputRow::AIR_ABSENT,
                        ..Default::default()
                    },
                    CountryGameScoreInputRow {
                        country: 801,
                        army_count: Some(8 + hour / 24),
                        navy_count: Some(0),
                        land_count: Some(5),
                        air_state: CountryGameScoreInputRow::AIR_ABSENT,
                        ..Default::default()
                    },
                ]),
            );
            put(TableId::AirBaseRegistrations, TableRows::AirBaseRegistrations(Vec::<AirBaseRegistrationRow>::new()));
            put(TableId::AirWingGameScoreStats, TableRows::AirWingGameScoreStats(Vec::<AirWingGameScoreStatsRow>::new()));
            put(
                TableId::Subjects,
                TableRows::Subjects(vec![SubjectRow {
                    overlord: 701,
                    subject: 801,
                    start_hour: 0,
                    end_hour: 0,
                    cancel: 0,
                    ..Default::default()
                }]),
            );
            extra(hour, &mut frame);
            frame
        })
        .collect() };
    let segments: Vec<Vec<Record>> = sessions
        .iter()
        .zip(1u64..)
        .map(|((hours, lift), id)| {
            let frames = session_frames(hours.clone(), *lift).into_iter().map(|frame| DecodedFrame { branch: id, ..frame }).collect();
            let mut input = records(id, frames);
            let Record::SessionStart(session) = &mut input[0] else {
                unreachable!("a recording starts with its session")
            };
            session.identity = identity.clone();
            if id > 1 {
                session.process_id = u32::try_from(id).unwrap();
                session.process_start_time = id;
            }
            if loads && id > 1 {
                input.remove(0);
                let Record::BranchStart(start) = &mut input[0] else {
                    unreachable!("a session's records start its branch")
                };
                start.session = 1;
                start.reason = replay_frame::branches::BranchReason::LoadSignal;
                start.loaded_hour = Some(start.first_hour);
                start.parent = replay_frame::branches::Parentage::Probable { branch: 1, hour: start.first_hour };
            }
            input
        })
        .collect();
    match written {
        Written::Native => write_native_with_facts(path, &options, &identity, campaign, &segments, recorded_tables()),
        Written::Recorded => record_native_with_facts(path, &options, &identity, campaign, &segments, recorded_tables()),
        Written::CompactedWhileOpen { opened_after, opened, compactions } => {
            let pack = facts_pack(&options, &identity, recorded_tables());
            *compactions = replay::campaign::fixtures::record_compacted_while_open(path, recorder_derive::writers(), campaign, &segments, Some(pack), opened_after, opened).unwrap();
        }
    }
}

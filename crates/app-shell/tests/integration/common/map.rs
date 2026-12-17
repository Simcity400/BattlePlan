use std::path::Path;
use std::sync::Arc;

use dashboard_base::test_fixtures::{NamedCountry, named_frame};
use replay_capture_spool::spool::Record;
use replay_data::cadence::is_refresh;
use replay_data::identity::Verification;
use replay_data::rows::{
    AirSortieModifierMetadataRow, ArmyIconInputRow, CampaignRow, ClockRow, CountryCounterInputRow, CountryVisibilityRow, DivisionMovementRow, DivisionPanelStatsRow, DivisionRow, DivisionStatusRow, DivisionTemplateIconRow, DivisionTemplateRow,
    FleetCounterInputRow, FleetRow, LandCombatDetailsRow, LandCombatRow, LandCombatSideRow, LandUnitOrderRow, LexicalTokenRow, LocalPlayerRow, MapEventFamily, MapEventFamilyHealth, MapEventsRow, PacketHour,
    ProvinceRow, ProvinceUnitOrderRow, Recorded, ReservedCountryIntelSample, ReservedCountryNamingRow, ReservedReverseVisibilityInputs, ReverseZeroVisibilityInputs, ShipCounterInputs, ShipModelRow, ShipRow, SimulationFeatureRow, StateFlagRow,
    StateRow, TableId, TableRows, TaskForceCounterInputRow, TaskForceMapMotionRow, TaskForceRow, TemplateSubunit, UnitIntelRow, WarRelationRow, WeatherRegionRow, ZeroSubjectInputs,
};
use replay_frame::frame::{DecodedFrame, TableView};

pub const HOURS: i32 = 49;
pub const FLIP: i32 = HOURS / 2;
const FIRST_ATTACK: i32 = 1;
const CAMPAIGN: &str = "6a2e5d1f-7c3b-4e8a-9f01-3d4e5f6a7b2c";
const EXECUTABLE: &[u8] = b"synthetic map executable";
const LANGUAGES: &str = "\u{feff}l_english:\n l_english: \"English\"\n";
const SUB_UNITS: &str = "sub_units = {\n\tzz_walkers = {\n\t\tgroup = zz_foot\n\t}\n}\n";
const UNIT_ICONS: &str = "spriteTypes = {\n\tspriteType = {\n\t\tname = \"GFX_unit_zz_walkers_icon_medium_white\"\n\t\ttexturefile = \"gfx/interface/zz_counter.dds\"\n\t\tnoOfFrames = 2\n\t}\n}\n";

const ZZA: u32 = 701;
const ZZB: u32 = 801;
const ZZA_SLOT: u32 = 7;
const SLOTS: usize = 9;
const SEA: u32 = 4;
const WALKERS: u32 = 10;
const ZZA_TEMPLATE: u64 = 7;
const ZZB_TEMPLATE: u64 = 8;
const ATTACKER: u64 = 1;
const RESERVE: u64 = 2;
const DEFENDER: u64 = 3;
const FLEET: u64 = 10;
const TASK_FORCE: u64 = 11;
const SHIP: u64 = 21;
const FULL: i64 = 100_000;
const DETECTED: i8 = 2;
const ATTACKING: u8 = 1;
const DEFENDING: u8 = 2;

const COUNTRIES: [NamedCountry; 2] = [
    NamedCountry { slot: ZZA_SLOT, id: ZZA, tag: "ZZA", name_tag: "", colour: [0.25, 0.5, 0.75], group: "zeal", military: 5 },
    NamedCountry { slot: 8, id: ZZB, tag: "ZZB", name_tag: "", colour: [0.75, 0.35, 0.25], group: "calm", military: 3 },
];

pub fn world(recording: &Path) -> synthetic_game::Built {
    let game = synthetic_game::Installation::new("map-sweep")
        .executable(EXECUTABLE)
        .file("localisation/languages.yml", LANGUAGES)
        .localisation("l_english", "zz_countries", &[("ZZA", "Zedland"), ("ZZB", "Bexmark")])
        .localisation("l_english", "zz_map_icons", &[("COMBAT_ICON_PROGRESS", "$VAL|%0$")])
        .with_map(&synthetic_game::Map::quarters())
        .file("common/units/zz_walkers.txt", SUB_UNITS)
        .file("interface/zz_walkers.gfx", UNIT_ICONS)
        .build();
    let tables = dashboard_core::test_fixtures::game::executable().words(synthetic_game::SETTINGS.iter().map(|(key, _)| *key)).executable(EXECUTABLE).build();
    engine_executable::executable_tables::enter(Some(tables));
    let gathered = content_reader_layers::gather(&content_reader_layers::GatherOptions {
        game_dir: game.game_dir.clone(),
        user_dir: game.user_dir.clone(),
        cache_dir: game.cache_dir.clone(),
        dlc_order: Some(Vec::new()),
    })
    .expect("the synthetic map installation's content is gathered");
    let executable = tables.identity();
    let mut identity = gathered.identity("synthetic".into(), executable.sha256, executable.size, "test".into(), [1; 32]).expect("the synthetic map installation has an identity");
    identity.verification = Verification::Verified { launcher: identity.roster(), memory: identity.roster() };
    let source = content_reader_layers::content::facts::Source { layers: &gathered.layers, withheld: Default::default(), loaded: Default::default() };
    let (pack, _) = content_reader_layers::content::facts::write(
        &source,
        &identity,
        Ok(engine_executable::executable_tables::recorded::encode(tables)),
        &game.cache_dir,
        &|| false,
        content_reader_key_names::equipment_facts::gather,
    )
    .expect("the game facts of the synthetic map installation are packed");
    let mut records = dashboard_core::test_fixtures::records(1, (0..HOURS).map(frame).collect());
    let Record::SessionStart(session) = &mut records[0] else {
        unreachable!("a capture's records start with its session")
    };
    session.identity = identity;
    replay_live::fixtures::record_with_facts(recording, recorder_derive::writers(), CAMPAIGN.as_bytes(), &[records], pack).expect("the synthetic map recording is written with its game facts");
    game
}

fn frame(hour: i32) -> DecodedFrame {
    let mut frame = named_frame(hour, &COUNTRIES);
    for table in TableId::ALL {
        if table.key_bits() != 0 && !table.retired() && !table.is_derived() && matches!(&*frame.tables[table.index()], TableView::Unavailable { .. }) {
            frame.tables[table.index()] = TableView::Complete(TableRows::empty(table)).into();
        }
    }
    for rows in campaign(hour) {
        let at = rows.table().index();
        frame.tables[at] = TableView::Complete(rows).into();
    }
    for table in TableId::ALL {
        if (hour == 0 || is_refresh(table, hour)) && matches!(&*frame.tables[table.index()], TableView::Complete(_)) {
            frame.metrics.table_ns[table.index()] = 1;
        }
    }
    frame
}

struct Front {
    combat: u64,
    province: u32,
    attacker_at: u32,
    defender_at: u32,
    fought: Option<i32>,
    province_1_controller: u32,
}

impl Front {
    fn at(hour: i32) -> Self {
        if hour < FLIP {
            Self { combat: 1, province: 3, attacker_at: 1, defender_at: 3, fought: (hour >= FIRST_ATTACK).then(|| hour - FIRST_ATTACK + 1), province_1_controller: ZZA }
        } else {
            Self { combat: 2, province: 1, attacker_at: 2, defender_at: 1, fought: Some(hour - FLIP + 1), province_1_controller: ZZB }
        }
    }
}

fn campaign(hour: i32) -> Vec<TableRows> {
    let front = Front::at(hour);
    let mut rows = vec![
        TableRows::Campaign(vec![CampaignRow { id: CAMPAIGN.as_bytes().to_vec(), start: Default::default() }]),
        TableRows::Clock(vec![ClockRow { hour, unit: Some(hour), ..Default::default() }]),
        TableRows::LocalPlayer(vec![LocalPlayerRow { country: ZZA, observer_country: 0 }]),
        TableRows::ReservedCountryNaming(vec![reserved(hour)]),
        TableRows::SimulationFeatures(vec![SimulationFeatureRow::default()]),
        TableRows::AirSortieModifierMetadata(vec![AirSortieModifierMetadataRow::default()]),
        TableRows::MapEvents(vec![quiet_map_events(hour)]),
        TableRows::CountryVisibility(vec![CountryVisibilityRow { country: ZZA, unit_modifier: 0 }, CountryVisibilityRow { country: ZZB, unit_modifier: 0 }]),
        TableRows::WarRelations(vec![WarRelationRow { first_country: ZZA, second_country: ZZB, ..Default::default() }]),
        TableRows::LexicalTokens(vec![LexicalTokenRow { token: WALKERS, literal: b"zz_walkers".to_vec() }]),
        TableRows::WeatherRegions(vec![WeatherRegionRow { id: 1, ..Default::default() }, WeatherRegionRow { id: 2, ..Default::default() }]),
    ];
    rows.extend(territory(&front));
    rows.extend(army(&front));
    rows.extend(navy());
    rows
}

fn territory(front: &Front) -> Vec<TableRows> {
    let province = |id: u32, state: u32, owner: u32, controller: u32| ProvinceRow { id, state, owner, controller, ..Default::default() };
    let zzb_controls_state_1 = front.province_1_controller == ZZB;
    let (zza_controlled, zzb_controlled) = if zzb_controls_state_1 { (Vec::new(), vec![1, 2]) } else { (vec![1], vec![2]) };
    vec![
        TableRows::Provinces(vec![province(1, 1, ZZA, front.province_1_controller), province(2, 1, ZZA, ZZA), province(3, 2, ZZB, ZZB), province(SEA, 0, 0, 0)]),
        TableRows::States(vec![StateRow { id: 1, owner: ZZA, controller: front.province_1_controller, ..Default::default() }, StateRow { id: 2, owner: ZZB, controller: ZZB, ..Default::default() }]),
        TableRows::StateFlags(vec![StateFlagRow { state: 1, ..Default::default() }, StateFlagRow { state: 2, ..Default::default() }]),
        TableRows::CountryCounterInputs(vec![counter_inputs(ZZA, ATTACKER, ZZB, vec![1], zza_controlled), counter_inputs(ZZB, DEFENDER, ZZA, vec![2], zzb_controlled)]),
    ]
}

fn counter_inputs(country: u32, first_division: u64, neighbour: u32, owned: Vec<u32>, controlled: Vec<u32>) -> CountryCounterInputRow {
    CountryCounterInputRow {
        country,
        first_division,
        owned_state_count: i32::try_from(owned.len()).expect("a few states"),
        controlled_state_count: i32::try_from(controlled.len()).expect("a few states"),
        core_states: Recorded::Value(Some(owned.clone())),
        owned_states: Recorded::Value(Some(owned)),
        controlled_states: Recorded::Value(Some(controlled)),
        army_leaders: Recorded::Value(Some(Vec::new())),
        navy_leaders: Recorded::Value(Some(Vec::new())),
        mio_policies: Recorded::Value(Some(Vec::new())),
        neighbors: Recorded::Value(Some(vec![neighbour])),
        co_belligerents: Recorded::Value(Some(Vec::new())),
        zero_war: Recorded::Value(Some([0, 0])),
        zero_subject: Recorded::Value(Some(ZeroSubjectInputs::default())),
        forward_visibility: Recorded::Value(Some(nobody())),
        ..Default::default()
    }
}

fn nobody() -> ReverseZeroVisibilityInputs {
    ReverseZeroVisibilityInputs { target: Some(0), war: Some([0, 0]), subject: Some(ZeroSubjectInputs::default()), military_access: Some(0) }
}

fn reserved(hour: i32) -> ReservedCountryNamingRow {
    ReservedCountryNamingRow {
        faction: Recorded::Value(Some(0)),
        reverse_visibility: Recorded::Value(Some(ReservedReverseVisibilityInputs { sample_hour: PacketHour::Host, cells: vec![Some(nobody()); SLOTS] })),
        country_intel_sample: Recorded::Value(Some(ReservedCountryIntelSample { sample_hour: hour, vector_count: 0 })),
        ..Default::default()
    }
}

fn quiet_map_events(hour: i32) -> MapEventsRow {
    let covered = MapEventFamilyHealth { installed: true, enabled: true, complete: true, ..Default::default() };
    MapEventsRow { epoch: 1, from_hour: hour - 1, to_hour: hour, first_sequence: 1, next_sequence: 1, health: [covered; MapEventFamily::COUNT], events: Vec::new() }
}

fn army(front: &Front) -> Vec<TableRows> {
    let division = |id: u64, owner: u32, template: u64, province: u32| DivisionRow { id, roster_owner: owner, logical_owner: owner, province, template, hit_points: FULL, organisation: FULL, ..Default::default() };
    let divisions = vec![division(ATTACKER, ZZA, ZZA_TEMPLATE, front.attacker_at), division(RESERVE, ZZA, ZZA_TEMPLATE, 2), division(DEFENDER, ZZB, ZZB_TEMPLATE, front.defender_at)];
    let in_combat = |division: u64, source: u32, role: u8, path: Vec<u32>| DivisionMovementRow {
        division,
        source,
        target: path.first().copied().unwrap_or(0),
        path_total: u32::try_from(path.len()).expect("a short path"),
        path,
        combat_role: role,
        combat_province: front.province,
        combat_count: 1,
        map_entity: 1,
        ..Default::default()
    };
    let standing = |division: u64, source: u32| DivisionMovementRow { division, source, map_entity: 1, ..Default::default() };
    let movement = match front.fought {
        Some(_) => vec![in_combat(ATTACKER, front.attacker_at, ATTACKING, vec![front.province]), standing(RESERVE, 2), in_combat(DEFENDER, front.defender_at, DEFENDING, Vec::new())],
        None => vec![standing(ATTACKER, front.attacker_at), standing(RESERVE, 2), standing(DEFENDER, front.defender_at)],
    };
    let land_combats: Vec<LandCombatRow> = front.fought.map(|duration| LandCombatRow { id: front.combat, province: front.province, duration, attackers: vec![ATTACKER], defenders: vec![DEFENDER], ..Default::default() }).into_iter().collect();
    let sides: Vec<LandCombatSideRow> = front.fought.map(|_| LandCombatSideRow { combat: front.combat, attacker_primary: vec![ZZA], defender_primary: vec![ZZB], ..Default::default() }).into_iter().collect();
    let details: Vec<LandCombatDetailsRow> = front.fought.map(|_| LandCombatDetailsRow { combat: front.combat, province: front.province, ..Default::default() }).into_iter().collect();
    let status = |division: u64, has_order: u8| DivisionStatusRow { division, supply_ratio: Some(FULL), supply_ratio_exact: Recorded::Value(Some(FULL)), strength_factor: FULL, has_order, ..Default::default() };
    let panel = |division: u64| DivisionPanelStatsRow { division, status_maxima: [Some(FULL), Some(FULL)], ..Default::default() };
    let template = |template: u64, owner: u32, name: &[u8]| DivisionTemplateRow { template, owner, name: name.to_vec(), ..Default::default() };
    let icon = |template: u64, country: u32| DivisionTemplateIconRow {
        template,
        priority_unit: WALKERS,
        priority_unit_name: b"zz_walkers".to_vec(),
        custom_icon: -1,
        representative: WALKERS,
        subunits: vec![TemplateSubunit { token: WALKERS, local: 0, count: 6 }],
        country: i32::try_from(country).expect("a country id"),
        ..Default::default()
    };
    let order = |province: u32, mixed: Vec<u64>| ProvinceUnitOrderRow { province, mixed, naval: Vec::new() };
    let mut occupants = vec![(front.attacker_at, ATTACKER), (2, RESERVE), (front.defender_at, DEFENDER), (SEA, TASK_FORCE)];
    occupants.sort_by_key(|&(province, unit)| (province, unit != RESERVE));
    let mut orders: Vec<ProvinceUnitOrderRow> = Vec::new();
    for (province, unit) in occupants {
        match orders.last_mut() {
            Some(last) if last.province == province => last.mixed.push(unit),
            _ => orders.push(order(province, vec![unit])),
        }
    }
    vec![
        TableRows::Divisions(divisions),
        TableRows::DivisionMovement(movement),
        TableRows::DivisionStatus(vec![status(ATTACKER, u8::from(front.fought.is_some())), status(RESERVE, 0), status(DEFENDER, 0)]),
        TableRows::DivisionPanelStats(vec![panel(ATTACKER), panel(RESERVE), panel(DEFENDER)]),
        TableRows::DivisionTemplates(vec![template(ZZA_TEMPLATE, ZZA, b"Zed Walkers"), template(ZZB_TEMPLATE, ZZB, b"Bex Walkers")]),
        TableRows::DivisionTemplateIcons(vec![icon(ZZA_TEMPLATE, ZZA), icon(ZZB_TEMPLATE, ZZB)]),
        TableRows::ArmyIconInputs([ATTACKER, RESERVE, DEFENDER].map(|division| ArmyIconInputRow { division, separate_counter: 0, alternate_template: 0 }).to_vec()),
        TableRows::ProvinceUnitOrder(orders),
        TableRows::LandUnitOrder(vec![LandUnitOrderRow { units: Recorded::Value(Some(vec![ATTACKER, RESERVE])) }]),
        TableRows::UnitIntel(vec![UnitIntelRow { unit: DEFENDER, ordinal: 0, viewer: ZZA_SLOT, level: DETECTED }]),
        TableRows::LandCombats(land_combats),
        TableRows::LandCombatSides(sides),
        TableRows::LandCombatDetails(details),
    ]
}

fn navy() -> Vec<TableRows> {
    vec![
        TableRows::Fleets(vec![FleetRow { id: FLEET, owner: ZZA, name: Recorded::Value(Some(b"Zed Home Fleet".to_vec())), ..Default::default() }]),
        TableRows::TaskForces(vec![TaskForceRow { id: TASK_FORCE, fleet: FLEET, roster_owner: ZZA, logical_owner: ZZA, province: SEA, ..Default::default() }]),
        TableRows::Ships(vec![ShipRow { id: SHIP, task_force: TASK_FORCE, strength: FULL, organisation: FULL, ..Default::default() }]),
        TableRows::ShipModels(vec![ShipModelRow {
            ship: SHIP,
            counter: Some(ShipCounterInputs { roster_ordinal: 0, definition_valid: 1, maximum_strength: FULL, maximum_organisation: FULL, ..Default::default() }),
            ..Default::default()
        }]),
        TableRows::TaskForceMapMotion(vec![TaskForceMapMotionRow {
            task_force: TASK_FORCE,
            movement_numerator: Recorded::Value(Some(0)),
            retreat: Recorded::Value(Some(0)),
            withdrawal: Recorded::Value(Some(0)),
            naval_transfer: Recorded::Value(Some(0)),
            combat_links: Recorded::Value(Some([0, 0])),
            ..Default::default()
        }]),
        TableRows::TaskForceCounterInputs(vec![TaskForceCounterInputRow { task_force: TASK_FORCE, received_supply_ratio: FULL, name: Recorded::Value(Some(b"1st Zed Flotilla".to_vec())), ..Default::default() }]),
        TableRows::FleetCounterInputs(vec![FleetCounterInputRow { fleet: FLEET, task_forces: vec![TASK_FORCE], mission_regions: Recorded::Value(Some(Arc::new(Vec::new()))), ..Default::default() }]),
    ]
}

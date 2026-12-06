use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use app_shell::chrome::{Act, Chrome, Shown};
use app_shell::details::aircraft::{
    Action as AircraftAction, AircraftPicker, CANT_BE_FLOWN, FREE_CAMERA, JobResult, LoadedCatalogue, NO_GAME_FOLDERS, Scope, close_id, eject_id, load_catalogue, load_reader_catalogue, origin_tab_id, row_id,
    trigger_id,
};
use app_shell::settings_page::DraftRefused;
use app_state::app::{App, AppEffect, AppEvent, Start};
use app_state::layout::GridMetrics;
use app_state::map::{AircraftState, AircraftStatus, CameraMode, MapEffect, MapEvent, MapSurface, ViewerChange};
use app_state::notice::Restored;
use app_state::session::{Branch, CampaignEffect, CampaignEvent, Joins, Recording, RecordingId, Role};
use app_state::settings::{Folders, PathSyntax};
use app_state::{Ignored, Outcome, Token};
use egui::accesskit::{Action, ActionRequest, NodeId, TreeId};
use native_air::aircraft_catalogue::{
    AircraftEntry, AircraftKind, ArtSource, CatalogueIndex, Origin, OriginFilter, PresentationVersion, Reference, Refusal, RefusalKind,
};
use playback_clock::Extent;
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};

fn offscreen_chrome() -> Chrome {
    let instance = viewer::embed::instance();
    let gpu = app_shell::shell::Gpu::new(&instance, None, None).expect("offscreen graphics device");
    let scale = Scale::new(1.0).unwrap();
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), scale);
    let styles = FamilyStyles::at(scale);
    Chrome::new(gpu.device(), gpu.format, &tokens, &styles, false)
}

fn synthetic_recording(id: &str, revision: &str) -> Recording {
    Recording {
        id: RecordingId(id.to_owned()),
        revision: revision.to_owned(),
        path: PathBuf::from(format!("/recordings/{id}-{revision}.battleplan")),
        name: id.to_owned(),
        player_slot: None,
        branches: vec![Branch { id: 1, extent: Extent { first: 0, last: 240 }, main: true, fork: None, gaps: Vec::new(), joins: Vec::new() }],
        notices: Vec::new(),
    }
}

fn ready_fly_app() -> (App, Token) {
    let start = Start {
        catalogue: app_shell::catalogue::build(),
        pages: Restored::Missing,
        settings: Restored::Missing,
        session: Folders::default(),
        set_aside: Folders::default(),
        notes: Restored::Missing,
        updates_off: Some("test".into()),
        content_ready: true,
        launch: None,
        built_in_themes: vec![app_state::settings::DEFAULT_THEME.to_owned()],
        paths: PathSyntax::Unix,
        grid: GridMetrics { row: 48.0, gap: 8.0 },
    };
    let (mut app, _) = App::new(start);
    let loaded = app.step(AppEvent::Load(PathBuf::from("/recordings/alpha-rev-1.battleplan"))).effects();
    let (role, open_token) = loaded
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Campaign(role, CampaignEffect::Open { token, .. }) => Some((*role, *token)),
            _ => None,
        })
        .expect("campaign open effect");
    let opened = app
        .step(AppEvent::Campaign(role, CampaignEvent::Opened { token: open_token, recording: synthetic_recording("alpha", "rev-1") }))
        .effects();
    let map_token = opened
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Map(MapSurface::Page, MapEffect::Create { token, .. }) => Some(*token),
            _ => None,
        })
        .expect("page map create effect");
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Created { token: map_token }));
    let fly = app.map().camera().with_mode(CameraMode::Fly);
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Camera(fly)));
    (app, map_token)
}

fn click_id(id: egui::Id) -> egui::Event {
    egui::Event::AccessKitActionRequest(ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: id.accesskit_id(),
        data: None,
    })
}

fn key_press(key: egui::Key) -> egui::Event {
    egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
}

fn run_chrome(
    chrome: &mut Chrome,
    app: &App,
    picker: &AircraftPicker,
    flags: &BTreeMap<String, Result<egui::TextureId, String>>,
    events: Vec<egui::Event>,
) -> Vec<Act> {
    let map = (!app.map().closed()).then(|| app.map().state().clone());
    let status = app.map().feedback().aircraft.as_ref();
    let empty_art = BTreeMap::new();
    let empty_flags = BTreeMap::new();
    let empty_unavailable = BTreeMap::new();
    let draft_refused = DraftRefused::default();
    let game = app_shell::map_settings::GameSettings::default();
    let mods = app_shell::map_mods::Mods::default();
    let text = scene_text::TextSystem::bundled_only();
    let shown = Shown {
        app,
        map: map.as_ref(),
        map_refused: None,
        map_loading: false,
        map_tile: None,
        grid_height: 0.0,
        semantics: &[],
        spots: &[],
        tooltips: &[],
        tooltip_art: &empty_art,
        country_flags: &empty_flags,
        row_choices: None,
        cells: None,
        unavailable: &empty_unavailable,
        header: None,
        diagnostics: None,
        draft_refused: &draft_refused,
        detail: None,
        announcement: None,
        map_access: None,
        aircraft: Some(picker.view(status, flags)),
        icon_menu: None,
        fonts: None,
        pointer: None,
        details: &[],
        prepared: None,
        recording: None,
        export: app_shell::export::dialog::Shown::default(),
        map_inputs: app_shell::map_gear::Inputs { game: &game, countries: &[], mods: &mods },
        encoders: None,
        text: &text,
        brand: None,
        maximised: false,
    };
    chrome.run(&shown, events, [1280, 800], 1.0, 1.0, 1.0 / 60.0, true).acts
}

fn apply_acts(app: &mut App, picker: &mut AircraftPicker, acts: Vec<Act>) -> Vec<AppEffect> {
    let mut effects = Vec::new();
    for act in acts {
        match act {
            Act::App(event) => effects.extend(app.step(*event).effects()),
            Act::Aircraft(action) => {
                picker.apply(action);
            }
            _ => {}
        }
    }
    effects
}

fn sample_scope(role: u16, id: &str, revision: &str) -> Scope {
    Scope {
        role: Role(role),
        recording: RecordingId(id.to_owned()),
        revision: revision.to_owned(),
        joins: Joins::default(),
        game: Some(PathBuf::from("/synthetic-game")),
        user: Some(PathBuf::from("/synthetic-user")),
    }
}

fn make_entry(name: &str, label: &str, country: Option<&str>, origin: Option<Origin>, refusal: Option<Refusal>) -> AircraftEntry {
    AircraftEntry {
        name: name.to_owned(),
        kind: AircraftKind::Entity,
        label: label.to_owned(),
        titles: vec![label.to_owned()],
        variants: Vec::new(),
        country: country.map(str::to_owned),
        references: country
            .map(|tag| vec![Reference::Ladder { key: name.to_owned(), prefix: Some(tag.to_owned()) }])
            .unwrap_or_default(),
        refusal,
        origin,
    }
}

fn load_into_picker(picker: &mut AircraftPicker, scope: Scope, index: Arc<CatalogueIndex>) {
    picker.sync_scope(Some(scope));
    picker.open();
    let job = picker.next_job().expect("expected job to load catalogue");
    assert!(picker.finish(JobResult { job_id: job.job_id, scope: job.scope, outcome: Ok(LoadedCatalogue::from_index(index)) }));
}

fn find_node(chrome: &Chrome, id: NodeId) -> Option<app_shell::chrome::A11y> {
    chrome.tree().into_iter().find(|node| node.id == id)
}

fn node_text(node: &app_shell::chrome::A11y) -> Option<&str> {
    node.label.as_deref().or(node.value.as_deref())
}

#[test]
fn trigger_opens_popover_selects_and_ejects_through_note_edit_and_shows_loading_then_refused() {
    let mut chrome = offscreen_chrome();
    let (mut app, map_token) = ready_fly_app();
    let mut picker = AircraftPicker::default();
    let flags = BTreeMap::new();
    let vanilla = Origin::Game { dlc: None };
    let cloud_mod = Origin::Mod { id: "cloud-mod".into(), name: "Cloud Mod".into() };
    let index = Arc::new(CatalogueIndex::new(
        PresentationVersion {
            recording_revision: "rev-1".into(),
            content_stack_key: [1; 32],
            visual_mods: Vec::new(),
            visual_revision: String::new(),
            language: "english".into(),
        },
        vec![
            make_entry("zz_kestrel_entity", "Sky Kestrel", Some("ZZA"), Some(vanilla.clone()), None),
            make_entry("zz_falcon_entity", "Cloud Falcon", Some("ZZB"), Some(cloud_mod.clone()), None),
            make_entry(
                "zz_broken_entity",
                "Broken Gull",
                None,
                Some(vanilla.clone()),
                Some(Refusal { kind: RefusalKind::NoGeometry, reason: "it names no pdxmesh".into() }),
            ),
        ],
        vec![vanilla, cloud_mod],
        Vec::new(),
    ));

    let map_mode = app.map().camera().with_mode(CameraMode::Map);
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Camera(map_mode)));
    let _ = run_chrome(&mut chrome, &app, &picker, &flags, Vec::new());
    assert!(find_node(&chrome, trigger_id().accesskit_id()).is_none(), "aircraft picker trigger is hidden in Map mode");

    let fly_mode = app.map().camera().with_mode(CameraMode::Fly);
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Camera(fly_mode)));
    picker.sync_scope(Some(sample_scope(0, "alpha", "rev-1")));
    let _ = run_chrome(&mut chrome, &app, &picker, &flags, Vec::new());
    let trigger = find_node(&chrome, trigger_id().accesskit_id()).expect("trigger shown in Fly mode");
    assert_eq!(trigger.label.as_deref(), Some("Aircraft: none, free camera"));

    let acts = run_chrome(&mut chrome, &app, &picker, &flags, vec![click_id(trigger_id())]);
    apply_acts(&mut app, &mut picker, acts);
    assert!(picker.is_open(), "clicking trigger opens popover");
    let job = picker.next_job().expect("opening starts catalogue job");
    assert!(picker.finish(JobResult { job_id: job.job_id, scope: job.scope, outcome: Ok(LoadedCatalogue::from_index(index)) }));

    let _ = run_chrome(&mut chrome, &app, &picker, &flags, Vec::new());
    let tree = chrome.tree();
    assert!(tree.iter().any(|n| node_text(n) == Some(FREE_CAMERA)), "shows free camera status");
    assert!(!tree.iter().any(|n| node_text(n).is_some_and(|l| l.contains(ArtSource::CurrentInstallation.label()))), "where the art came from goes to the log, not the picker");
    assert!(find_node(&chrome, row_id("zz_kestrel_entity").accesskit_id()).is_some());
    assert!(find_node(&chrome, row_id("zz_broken_entity").accesskit_id()).is_some());

    let acts = run_chrome(&mut chrome, &app, &picker, &flags, vec![click_id(row_id("zz_kestrel_entity"))]);
    let effects = apply_acts(&mut app, &mut picker, acts);
    let g1 = effects
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Map(MapSurface::Page, MapEffect::Configure { generation, camera, .. }) => {
                assert_eq!(camera.active_aircraft(), Some("zz_kestrel_entity"));
                Some(*generation)
            }
            _ => None,
        })
        .expect("selecting a flyable aircraft emits Configure for only the chosen model");
    assert_eq!(app.notes().value().of(&RecordingId("alpha".into())).and_then(|n| n.aircraft.as_deref()), Some("zz_kestrel_entity"), "persisted through NoteEdit::Aircraft");
    assert!(picker.is_open(), "popover remains open after picking so Loading/Refused feedback is visible");

    let _ = run_chrome(&mut chrome, &app, &picker, &flags, Vec::new());
    assert!(chrome.tree().iter().any(|n| node_text(n) == Some(format!("Sky Kestrel {}", app_shell::missing::BUSY).as_str())));

    app.step(AppEvent::Map(
        MapSurface::Page,
        MapEvent::Changed {
            token: map_token,
            generation: g1,
            change: ViewerChange::Aircraft(AircraftStatus {
                aircraft: Some("zz_kestrel_entity".into()),
                state: AircraftState::Refused("missing mesh asset".into()),
            }),
        },
    ));
    let _ = run_chrome(&mut chrome, &app, &picker, &flags, Vec::new());
    let tree = chrome.tree();
    assert!(tree.iter().any(|n| n.role == "Alert" && node_text(n).is_some_and(|l| l.contains("Sky Kestrel can’t be flown"))), "refused state shows alert banner");
    assert!(!tree.iter().any(|n| node_text(n).is_some_and(|l| l.contains("missing mesh asset"))), "the refusal's reason goes to the log, not the banner");

    let acts = run_chrome(&mut chrome, &app, &picker, &flags, vec![click_id(row_id("zz_falcon_entity"))]);
    let effects = apply_acts(&mut app, &mut picker, acts);
    let g2 = effects
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Map(MapSurface::Page, MapEffect::Configure { generation, camera, .. }) => {
                assert_eq!(camera.active_aircraft(), Some("zz_falcon_entity"));
                Some(*generation)
            }
            _ => None,
        })
        .expect("switching aircraft emits new Configure");
    assert!(g2 > g1);
    assert_eq!(
        app.step(AppEvent::Map(
            MapSurface::Page,
            MapEvent::Changed {
                token: map_token,
                generation: g1,
                change: ViewerChange::Aircraft(AircraftStatus {
                    aircraft: Some("zz_kestrel_entity".into()),
                    state: AircraftState::Ready,
                }),
            },
        )),
        Outcome::Ignored(Ignored::Stale),
        "stale viewer status from earlier model is rejected"
    );
    app.step(AppEvent::Map(
        MapSurface::Page,
        MapEvent::Changed {
            token: map_token,
            generation: g2,
            change: ViewerChange::Aircraft(AircraftStatus { aircraft: Some("zz_falcon_entity".into()), state: AircraftState::Ready }),
        },
    ));
    let _ = run_chrome(&mut chrome, &app, &picker, &flags, Vec::new());
    assert!(chrome.tree().iter().any(|n| node_text(n) == Some("Flying Cloud Falcon")));
    assert!(find_node(&chrome, eject_id().accesskit_id()).is_some(), "Eject button shown while flying an aircraft");

    let acts = run_chrome(&mut chrome, &app, &picker, &flags, vec![click_id(eject_id())]);
    let effects = apply_acts(&mut app, &mut picker, acts);
    assert!(effects.iter().any(|effect| matches!(effect, AppEffect::Map(MapSurface::Page, MapEffect::Configure { camera, .. }) if camera.aircraft.is_none())));
    assert_eq!(app.notes().value().of(&RecordingId("alpha".into())).and_then(|n| n.aircraft.as_deref()), None, "eject clears persisted aircraft");

    let acts = run_chrome(&mut chrome, &app, &picker, &flags, vec![key_press(egui::Key::Escape)]);
    apply_acts(&mut app, &mut picker, acts);
    assert!(!picker.is_open(), "Escape closes the popover");
    assert_eq!(app.map().camera().mode, CameraMode::Fly, "Escape on popover does not leave Fly mode");

    let acts = run_chrome(&mut chrome, &app, &picker, &flags, vec![click_id(trigger_id())]);
    apply_acts(&mut app, &mut picker, acts);
    assert!(picker.is_open());
    let _ = run_chrome(&mut chrome, &app, &picker, &flags, Vec::new());
    let acts = run_chrome(&mut chrome, &app, &picker, &flags, vec![click_id(close_id())]);
    apply_acts(&mut app, &mut picker, acts);
    assert!(!picker.is_open(), "Close button closes the popover");
}

#[test]
fn virtual_list_filters_by_search_and_origin_keeps_stable_ids_and_disables_refused_rows() {
    let mut chrome = offscreen_chrome();
    let (mut app, _) = ready_fly_app();
    let mut picker = AircraftPicker::default();
    let vanilla = Origin::Game { dlc: None };
    let cloud_mod = Origin::Mod { id: "cloud-mod".into(), name: "Cloud Mod".into() };
    let mut entries = Vec::new();
    for i in 0..180 {
        entries.push(make_entry(&format!("zz_v_{i:03}_entity"), &format!("Sky Bird {i:03}"), Some("ZZA"), Some(vanilla.clone()), None));
    }
    entries.push(make_entry("zz_cloud_hero_entity", "Zephyr Mod Hero", Some("ZZB"), Some(cloud_mod.clone()), None));
    entries.push(make_entry(
        "zz_cloud_broken_entity",
        "Zephyr Broken",
        Some("ZZB"),
        Some(cloud_mod.clone()),
        Some(Refusal { kind: RefusalKind::Declaration, reason: "bad entity inheritance".into() }),
    ));
    let index = Arc::new(CatalogueIndex::new(
        PresentationVersion {
            recording_revision: "rev-1".into(),
            content_stack_key: [2; 32],
            visual_mods: Vec::new(),
            visual_revision: String::new(),
            language: "english".into(),
        },
        entries,
        vec![vanilla, cloud_mod],
        Vec::new(),
    ));
    load_into_picker(&mut picker, sample_scope(0, "alpha", "rev-1"), index);

    let mut flags = BTreeMap::new();
    flags.insert("ZZA".to_owned(), Err("No flag file for ZZA in current installation".to_owned()));
    flags.insert("ZZB".to_owned(), Err("No flag file for ZZB in current installation".to_owned()));

    let _ = run_chrome(&mut chrome, &app, &picker, &flags, Vec::new());
    let rendered_rows = chrome
        .tree()
        .into_iter()
        .filter(|node| node.role == "Button" && node.label.as_deref().is_some_and(|l| l.starts_with("Sky Bird ")))
        .count();
    assert!(rendered_rows > 0 && rendered_rows < 30, "virtual list renders only the visible slice, not all 180 rows (rendered {rendered_rows})");

    let mod_tab = origin_tab_id(Some(&OriginFilter::Mod("cloud-mod".into())));
    let acts = run_chrome(&mut chrome, &app, &picker, &flags, vec![click_id(mod_tab)]);
    apply_acts(&mut app, &mut picker, acts);
    assert_eq!(picker.origin(), Some(&OriginFilter::Mod("cloud-mod".into())));

    let _ = run_chrome(&mut chrome, &app, &picker, &flags, Vec::new());
    let hero_before = find_node(&chrome, row_id("zz_cloud_hero_entity").accesskit_id()).expect("mod hero visible");
    let broken = find_node(&chrome, row_id("zz_cloud_broken_entity").accesskit_id()).expect("refused mod aircraft stays listed");
    assert!(node_text(&broken).is_some_and(|l| !l.contains("bad entity inheritance")), "a refused row gives no reason: {:?}", broken);
    assert!(chrome.tree().iter().any(|n| node_text(n) == Some(&format!("{CANT_BE_FLOWN} · 1"))));

    let acts = run_chrome(&mut chrome, &app, &picker, &flags, vec![click_id(row_id("zz_cloud_broken_entity"))]);
    let effects = apply_acts(&mut app, &mut picker, acts);
    assert!(effects.is_empty(), "clicking a refused row cannot select it to fly");
    assert_eq!(app.map().camera().aircraft, None);

    picker.apply(AircraftAction::Query("Zephyr Mod Hero".into()));
    let _ = run_chrome(&mut chrome, &app, &picker, &flags, Vec::new());
    let hero_after = find_node(&chrome, row_id("zz_cloud_hero_entity").accesskit_id()).expect("filtered hero visible");
    assert_eq!(hero_before.id, hero_after.id, "content-keyed row id stays stable across filtering and reordering");
}

#[test]
fn missing_art_failure_banner_shows_named_reason_and_retry_button() {
    let mut chrome = offscreen_chrome();
    let (mut app, _) = ready_fly_app();
    let mut picker = AircraftPicker::default();
    let flags = BTreeMap::new();
    picker.sync_scope(Some(Scope {
        role: Role(0),
        recording: RecordingId("alpha".into()),
        revision: "rev-1".into(),
        joins: Joins::default(),
        game: None,
        user: None,
    }));
    picker.open();
    assert!(picker.next_job().is_none());
    assert_eq!(picker.failed(), Some(NO_GAME_FOLDERS));

    let _ = run_chrome(&mut chrome, &app, &picker, &flags, Vec::new());
    let tree = chrome.tree();
    assert!(tree.iter().any(|n| node_text(n) == Some(NO_GAME_FOLDERS)), "missing game folders show named refusal");
    let retry_node = tree
        .iter()
        .find(|n| n.role == "Button" && node_text(n) == Some(app_shell::chrome::TRY_AGAIN))
        .expect("failure banner offers Try again");
    let acts = run_chrome(
        &mut chrome,
        &app,
        &picker,
        &flags,
        vec![egui::Event::AccessKitActionRequest(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: retry_node.id,
            data: None,
        })],
    );
    apply_acts(&mut app, &mut picker, acts);
    assert!(picker.failed().is_none(), "clicking Try again clears failure to retry");
}

#[test]
fn load_catalogue_builds_off_frame_from_synthetic_recording_without_parsing_mesh_geometry() {
    let root = std::env::temp_dir().join(format!("bp-aircraft-picker-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    let equipments = concat!(
        "equipments = {\n",
        "  zz_scout_frame = { is_archetype = yes type = fighter }\n",
        "  zz_scout_frame_1 = { archetype = zz_scout_frame }\n",
        "}\n",
    );
    let gfx = concat!(
        "objectTypes = {\n",
        "  pdxmesh = { name = \"zz_kestrel_mesh\" file = \"gfx/models/zz_kestrel.mesh\" }\n",
        "}\n",
    );
    let assets = concat!(
        "entity = { name = \"zz_kestrel_entity\" pdxmesh = \"zz_kestrel_mesh\" }\n",
        "entity = { name = \"zz_ghost_entity\" }\n",
    );
    let pools = "default = { zz_scout_frame = { pool = { models = { zz_kestrel_entity zz_ghost_entity } } } }";
    let localisation = "\u{feff}l_english:\n zz_scout_frame:0 \"Sky Kestrel Mk I\"\n zz_scout_frame_1:0 \"Sky Kestrel Mk I\"\n";

    let files = [
        (
            "map/default.map",
            "definitions=definition.csv provinces=provinces.bmp terrain=terrain.bmp rivers=rivers.bmp heightmap=heightmap.bmp tree_definition=trees.bmp continent=continent.txt",
        ),
        ("map/continent.txt", "continents={zz_continent}"),
        ("common/units/equipment/zz_planes.txt", equipments),
        ("gfx/models/zz_planes.gfx", gfx),
        ("gfx/models/zz_kestrel.mesh", "NOT-A-VALID-PDXMESH-GEOMETRY-FILE"),
        ("gfx/entities/zz_planes.asset", assets),
        ("gfx/interface/equipmentdesigner/graphic_db/00_zz_planes.txt", pools),
        ("localisation/english/zz_planes_l_english.yml", localisation),
    ];
    let tokens = [(7, "zz_scout_frame_1")];
    let frames = || {
        (94..=118)
            .map(|hour| match hour {
                118 => dashboard_base::test_fixtures::designs_frame(hour, &tokens, &[(1, 7, "zz_kestrel_entity", "Kestrel Production"), (2, 7, "zz_phantom_entity", "Phantom")]),
                _ => dashboard_base::test_fixtures::designs_frame(hour, &tokens, &[(1, 7, "zz_kestrel_entity", "Kestrel Prototype")]),
            })
            .collect()
    };
    let (path, content_options) = dashboard_base::test_fixtures::recording_with_facts_frames(&root, &files, frames(), false);
    let native = dashboard_base::test_fixtures::native_recording_with_facts_frames(&root, &files, frames());

    let game_dir = content_options.options.game_dir;
    let user_dir = content_options.options.user_dir;
    let cache_dir = root.join("cache");
    let revision = "synthetic-rev-1".to_owned();

    let cancelled = AtomicBool::new(true);
    let cancelled_result = std::thread::spawn({
        let (path, revision, game_dir, user_dir, cache_dir) = (path.clone(), revision.clone(), game_dir.clone(), user_dir.clone(), cache_dir.clone());
        move || load_catalogue(&path, &revision, &BTreeMap::new(), None, &game_dir, &user_dir, &cache_dir, None, &cancelled)
    })
    .join()
    .unwrap();
    assert!(cancelled_result.is_err(), "pre-cancelled job stops immediately");

    let active = AtomicBool::new(false);
    let loaded = std::thread::spawn({
        let (path, revision, game_dir, user_dir, cache_dir) = (path.clone(), revision.clone(), game_dir.clone(), user_dir.clone(), cache_dir.clone());
        move || load_catalogue(&path, &revision, &BTreeMap::new(), None, &game_dir, &user_dir, &cache_dir, None, &active)
    })
    .join()
    .unwrap()
    .expect("catalogue builds off-frame without parsing .mesh geometry");

    let recording = loaded.recording.expect("recording index built");
    let presented = match loaded.catalogue {
        app_shell::details::aircraft::BuiltCatalogue::Presented(presented) => presented,
        _ => panic!("expected PresentedCatalogue"),
    };
    assert_eq!(presented.art_source(), ArtSource::CurrentInstallation);
    let kestrel = presented.entry_by_name("zz_kestrel_entity").expect("flyable aircraft listed");
    assert!(kestrel.is_flyable(), "catalogue checks descriptors only and never parses .mesh geometry bytes: {:?}", kestrel.refusal);
    assert_eq!(kestrel.label, "Sky Kestrel Mk I");

    let ghost = presented.entry_by_name("zz_ghost_entity").expect("refused aircraft stays listed");
    let refusal = ghost.refusal.as_ref().expect("entity with no pdxmesh is refused by name");
    assert_eq!(refusal.kind, RefusalKind::NoGeometry);
    assert!(!refusal.reason.is_empty());

    let designs = recording.designs().to_vec();
    assert!(designs.iter().any(|design| design.model == "zz_kestrel_entity" && design.variants == ["Kestrel Production", "Kestrel Prototype"]), "every name a recorded design had is kept: {designs:?}");
    assert!(designs.iter().any(|design| design.model == "zz_phantom_entity"), "a design whose model the installation lacks is still read: {designs:?}");
    let recorded = replay::campaign::recorded::Recorded::open_path(&native).unwrap();
    let on_reader = {
        let cancel = AtomicBool::new(false);
        load_reader_catalogue(&recorded, &revision, &game_dir, &user_dir, &cache_dir, None, &cancel).expect("a new-format recording's aircraft are read through its reader")
    };
    let reader_recording = on_reader.recording.expect("recording index built from the reader");
    assert_eq!(reader_recording.designs(), designs.as_slice(), "the reader reads the designs the old format holds");
    let reader_presented = match on_reader.catalogue {
        app_shell::details::aircraft::BuiltCatalogue::Presented(presented) => presented,
        _ => panic!("expected PresentedCatalogue"),
    };
    assert_eq!(reader_presented.index().entries().collect::<Vec<_>>(), presented.index().entries().collect::<Vec<_>>(), "the picker lists the same aircraft, names and refusals on both formats");
    assert!(load_reader_catalogue(&recorded, &revision, &game_dir, &user_dir, &cache_dir, None, &AtomicBool::new(true)).is_err(), "a cancelled reader job stops");

    let reused = std::thread::spawn(move || {
        let cancel = AtomicBool::new(false);
        load_catalogue(&path, &revision, &BTreeMap::new(), None, &game_dir, &user_dir, &cache_dir, Some(Arc::clone(&recording)), &cancel)
    })
    .join()
    .unwrap()
    .expect("cached recording index is reused on matching revision");
    assert_eq!(reused.recording.as_ref().unwrap().recording_revision(), "synthetic-rev-1");

    let _ = std::fs::remove_dir_all(&root);
}

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use app_shell::chrome::{Act, Chrome, FailureDetail, Shown};
use app_shell::input::{Routed, code, key_released, route};
use app_shell::map_controls::{CAMERA, CAMERA_OVERLAYS, FLY, MAP, OVERLAYS, WALK};
use app_state::app::{App, AppEffect, AppEvent, Location, Start};
use app_state::input::{Delivery, InputEffect, InputEvent, Surface};
use app_state::layout::GridMetrics;
use app_state::leaving::{Leave, Leaving};
use app_state::library::{Entry, LibraryEffect, LibraryEvent};
use app_state::map::{Borrow, Camera, CameraMode, MapEffect, MapEvent, MapSurface, ViewerChange};
use app_state::notice::Restored;
use app_state::pages::PagesEvent;
use app_state::playback::PlaybackEvent;
use app_state::session::{Branch, CampaignEffect, CampaignEvent, NoteEdit, Recording, RecordingId};
use app_state::settings::{Folders, PathSyntax};
use app_state::{Ignored, Outcome, Token};
use egui::accesskit::{Action, ActionRequest, NodeId, TreeId};
use playback_clock::Extent;
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};

fn shared_gpu() -> &'static app_shell::shell::Gpu {
    static GPU: std::sync::OnceLock<app_shell::shell::Gpu> = std::sync::OnceLock::new();
    GPU.get_or_init(|| {
        let instance = viewer::embed::instance();
        app_shell::shell::Gpu::new(&instance, None, None).expect("offscreen graphics device")
    })
}

fn offscreen_chrome() -> Chrome {
    let gpu = shared_gpu();
    let scale = Scale::new(1.0).unwrap();
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), scale);
    let styles = FamilyStyles::at(scale);
    Chrome::new(gpu.device(), gpu.format, &tokens, &styles, false)
}

fn synthetic_recording(id: &str) -> Recording {
    Recording {
        id: RecordingId(id.to_owned()),
        origin: id.into(),
        revision: format!("rev-{id}"),
        path: PathBuf::from(format!("/recordings/{id}.battleplan")),
        name: id.to_owned(),
        branches: vec![Branch { id: 1, player_slot: None, extent: Extent { first: 0, last: 240 }, main: true, fork: None, gaps: Vec::new(), joins: Vec::new() }],
        notices: Vec::new(),
        map_levels: Default::default(),
    }
}

fn ready_map_app() -> (App, Token, u64) {
    let start = Start {
        catalogue: app_shell::catalogue::build(),
        pages: Restored::Missing,
        settings: Restored::Missing,
        session: Folders::default(),
        set_aside: Folders::default(),
        notes: Restored::Missing,
        simulator: Restored::Missing,
        updates_off: Some("test".into()),
        content_ready: true,
        launch: None,
        paths: PathSyntax::Unix,
        grid: GridMetrics { row: 48.0, gap: 8.0, least: 300.0 },
    };
    let (mut app, _) = App::new(start);
    let loaded = app.step(AppEvent::Load(PathBuf::from("/recordings/alpha.battleplan"))).effects();
    let (role, open_token) = loaded
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Campaign(role, CampaignEffect::Open { token, .. }) => Some((*role, *token)),
            _ => None,
        })
        .expect("campaign open effect");
    let opened = app
        .step(AppEvent::Campaign(role, CampaignEvent::Opened { token: open_token, recording: synthetic_recording("alpha") }))
        .effects();
    let (map_token, _) = opened
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Map(MapSurface::Page, MapEffect::Create { token, generation, .. }) => Some((*token, *generation)),
            _ => None,
        })
        .expect("page map create effect");
    let created = app.step(AppEvent::Map(MapSurface::Page, MapEvent::Created { token: map_token })).effects();
    let generation = created
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Map(MapSurface::Page, MapEffect::Configure { generation, .. }) => Some(*generation),
            _ => None,
        })
        .expect("initial map configure effect");
    (app, map_token, generation)
}

fn remade(effects: &[AppEffect]) -> Token {
    effects
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Map(MapSurface::Page, MapEffect::Create { token, .. }) => Some(*token),
            _ => None,
        })
        .expect("returning to the Map page makes its map again")
}

fn run_chrome(chrome: &mut Chrome, app: &App, detail: Option<&FailureDetail>, events: Vec<egui::Event>) -> Vec<Act> {
    run_chrome_full(chrome, app, detail, events, false)
}

fn run_chrome_full(chrome: &mut Chrome, app: &App, detail: Option<&FailureDetail>, events: Vec<egui::Event>, full_screen: bool) -> Vec<Act> {
    run_chrome_with(chrome, app, detail, events, full_screen, None, None).acts
}

fn bundled_text() -> &'static scene_text::TextSystem {
    static TEXT: std::sync::OnceLock<scene_text::TextSystem> = std::sync::OnceLock::new();
    TEXT.get_or_init(scene_text::TextSystem::bundled_only)
}

fn run_chrome_with(chrome: &mut Chrome, app: &App, detail: Option<&FailureDetail>, events: Vec<egui::Event>, full_screen: bool, map_loading: Option<String>, map_refused: Option<&str>) -> app_shell::chrome::Out {
    let map = (!app.map().closed()).then(|| app.map().state().clone());
    let empty_unavailable = BTreeMap::new();
    let game = app_shell::map_settings::GameSettings::default();
    let mods = app_shell::map_mods::Mods::default();
    let text = bundled_text();
    let shown = Shown {
        open_failure: app_shell::io::open_failure,
        app,
        map: map.as_ref(),
        map_refused,
        map_loading,
        page_note: None,
        map_pane_cut: None,
        upgrades: BTreeMap::new(),
        map_tile: None,
        grid_height: 0.0,
        grid_inset: 0.0,
        semantics: &[],
        spots: &[],
        tooltips: &[],
        row_choices: None,
        widget_country_name: &|_, _| None,
        cells: None,
        unavailable: &empty_unavailable,
        drilled_previews: Default::default(),
        map_still: None,
        header: None,
        diagnostics: None,
        detail,
        announcement: None,
        map_access: None,
        map_ring: None,
        icon_menu: None,
        fonts: None,
        uses: &[],
        inspected: None,
        pointer: None,
        details: &[],
        aircraft: None,
        recording: None,
        export: app_shell::export::dialog::Shown::default(),
        map_inputs: app_shell::map_gear::Inputs { game: &game, countries: &[], mods: &mods, visual_notes: Vec::new() },
        encoders: None,
        version: "0.1.0",
        text,
        brand: None,
        maximised: false,
        full_screen,
        agent: None,
        stage: &app_base::ui_types::Stage::Setting,
    };
    chrome.run(&shown, events, [1500, 800], 1.0, 1.0, 1.0 / 60.0, true)
}

fn button_id(chrome: &Chrome, label: &str) -> Option<NodeId> {
    chrome.tree().into_iter().find(|node| node.role == "Button" && node.label.as_deref() == Some(label)).map(|node| node.id)
}

fn click_node(chrome: &Chrome, label: &str) -> egui::Event {
    let target_node = button_id(chrome, label).unwrap_or_else(|| panic!("missing button {label}"));
    egui::Event::AccessKitActionRequest(ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node,
        data: None,
    })
}

fn apply_acts(app: &mut App, acts: Vec<Act>) -> Vec<AppEffect> {
    let mut effects = Vec::new();
    for act in acts {
        if let Act::App(event) = act {
            effects.extend(app.step(*event).effects());
        }
    }
    effects
}

struct StubViewerGrab {
    captured: bool,
    pointer_grabbed: bool,
}

impl StubViewerGrab {
    fn new() -> Self {
        Self { captured: false, pointer_grabbed: false }
    }

    fn capture(&mut self) -> Option<bool> {
        self.captured = true;
        if self.captured != self.pointer_grabbed {
            self.pointer_grabbed = true;
            Some(true)
        } else {
            None
        }
    }

    fn escape(&mut self) -> Option<bool> {
        self.captured = false;
        if self.captured != self.pointer_grabbed {
            self.pointer_grabbed = false;
            Some(false)
        } else {
            None
        }
    }

    fn release_input(&mut self) {
        self.captured = false;
        self.pointer_grabbed = false;
    }

    fn reconcile(&mut self, app: &mut App, grab_cmd: Option<bool>, covered: bool, window_focused: bool) -> Vec<AppEffect> {
        let mut effects = Vec::new();
        match grab_cmd {
            Some(on) => {
                effects.extend(app.step(AppEvent::Input(InputEvent::Grab { surface: Surface::Map(0), on: on && !covered && window_focused })).effects());
            }
            None if (covered || !window_focused) && app.input().grab().is_some() => {
                effects.extend(app.step(AppEvent::Input(InputEvent::Grab { surface: Surface::Map(0), on: false })).effects());
            }
            None => {}
        }
        if effects.iter().any(|effect| matches!(effect, AppEffect::Input(InputEffect::Grab(false))))
            || (self.pointer_grabbed && app.input().grab().is_none())
        {
            self.release_input();
        }
        effects
    }
}

fn focus_and_lost_key_up_release_held_keys_and_route_raw_mouse_look_to_focused_map() {
    app_shell::install();
    let (mut app, _, _) = ready_map_app();
    let map_pos = egui::pos2(600.0, 400.0);
    let over = |at: egui::Pos2| if at.y >= 100.0 { Surface::Map(0) } else { Surface::Chrome };

    let down = egui::Event::PointerButton { pos: map_pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE };
    let Routed::Router(input) = route(&down, over, Some(map_pos)) else { panic!("expected router event") };
    app.step(AppEvent::Input(input));
    app.step(AppEvent::Input(InputEvent::Focus(Surface::Map(0))));
    let up = egui::Event::PointerButton { pos: map_pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE };
    let Routed::Router(release_click) = route(&up, over, Some(map_pos)) else { panic!("expected router release") };
    app.step(AppEvent::Input(release_click));
    assert_eq!(app.input().focus(), Surface::Map(0));

    let look = egui::Event::MouseMoved(egui::vec2(14.0, -6.0));
    assert!(matches!(route(&look, over, Some(map_pos)), Routed::Focused), "raw mouse look routes to the focused surface");

    let press_w = egui::Event::Key { key: egui::Key::W, physical_key: Some(egui::Key::W), pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    let Routed::Router(key_down) = route(&press_w, over, Some(map_pos)) else { panic!("expected key down") };
    let delivered = app.step(AppEvent::Input(key_down)).effects();
    assert!(matches!(delivered.as_slice(), [AppEffect::Input(InputEffect::Deliver { to: Surface::Map(0), input: Delivery::KeyDown { .. } })]));

    app.step(AppEvent::Input(InputEvent::Grab { surface: Surface::Map(0), on: true }));
    assert_eq!(app.input().grab(), Some(Surface::Map(0)));

    let blur = egui::Event::WindowFocused(false);
    let Routed::Router(lost) = route(&blur, over, Some(map_pos)) else { panic!("expected FocusLost") };
    let released = app.step(AppEvent::Input(lost)).effects();
    assert!(released.contains(&AppEffect::Input(InputEffect::Grab(false))));
    assert!(released.contains(&AppEffect::Input(InputEffect::Released { pointers: Vec::new(), keys: vec![(Surface::Map(0), code(egui::Key::W, Some(egui::Key::W)))] })));
    assert!(matches!(key_released(egui::Key::W), egui::Event::Key { key: egui::Key::W, pressed: false, .. }));

    let orphan_up = egui::Event::Key { key: egui::Key::W, physical_key: Some(egui::Key::W), pressed: false, repeat: false, modifiers: egui::Modifiers::NONE };
    let Routed::Router(key_up) = route(&orphan_up, over, Some(map_pos)) else { panic!("expected key up") };
    assert_eq!(app.step(AppEvent::Input(key_up)), Outcome::Ignored(Ignored::NotNow));

    let Routed::Router(key_down_again) = route(&press_w, over, Some(map_pos)) else { panic!() };
    app.step(AppEvent::Input(key_down_again));
    app.step(AppEvent::Input(InputEvent::Focus(Surface::Chrome)));
    let Routed::Router(delayed_up) = route(&orphan_up, over, Some(map_pos)) else { panic!() };
    let routed_up = app.step(AppEvent::Input(delayed_up)).effects();
    assert_eq!(
        routed_up,
        vec![AppEffect::Input(InputEffect::Deliver { to: Surface::Map(0), input: Delivery::KeyUp { code: code(egui::Key::W, Some(egui::Key::W)) } })],
        "releasing a key after focus moves to Chrome still goes to the map that held it"
    );
}

fn toolbar_and_f12_order_and_viewer_escape_stay_synchronised_with_generation_guard() {
    app_shell::install();
    let mut chrome = offscreen_chrome();
    let (mut app, token, g1) = ready_map_app();
    app.step(AppEvent::Note(NoteEdit::Aircraft(RecordingId("alpha".into()), Some("kestrel".into()))));
    let g1 = app.map().generation().max(g1);

    let _ = run_chrome(&mut chrome, &app, None, Vec::new());
    assert!(chrome.tree().iter().any(|n| n.role == "Group" && n.label.as_deref() == Some(CAMERA)));
    assert!(button_id(&chrome, MAP).is_some() && button_id(&chrome, FLY).is_some() && button_id(&chrome, WALK).is_some());
    assert!(button_id(&chrome, OVERLAYS).is_none());

    let click_fly = click_node(&chrome, FLY);
    let acts = run_chrome(&mut chrome, &app, None, vec![click_fly]);
    let effects = apply_acts(&mut app, acts);
    let g2 = effects
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Map(MapSurface::Page, MapEffect::Configure { generation, camera, .. }) => {
                assert_eq!(camera, &Camera { mode: CameraMode::Fly, overlays: false, aircraft: Some("kestrel".into()) });
                Some(*generation)
            }
            _ => None,
        })
        .expect("toolbar Fly emits Configure");
    assert!(g2 > g1);

    let stale = app.step(AppEvent::Map(MapSurface::Page, MapEvent::Changed { token, generation: g1, change: ViewerChange::Camera { mode: CameraMode::Map, overlays: false } }));
    assert_eq!(stale, Outcome::Ignored(Ignored::Stale), "old generation viewer report cannot overwrite newer toolbar choice");
    assert_eq!(app.map().camera().mode, CameraMode::Fly);

    let _ = run_chrome(&mut chrome, &app, None, Vec::new());
    assert!(chrome.tree().iter().any(|n| n.role == "Group" && n.label.as_deref() == Some(CAMERA_OVERLAYS)));
    assert!(button_id(&chrome, OVERLAYS).is_some());

    let f12 = app.step(AppEvent::Map(MapSurface::Page, MapEvent::Changed { token, generation: g2, change: ViewerChange::Camera { mode: CameraMode::Walk, overlays: false } }));
    assert_eq!(f12, Outcome::none(), "F12 from Fly to Walk updates app-state without echoing Configure back");
    assert_eq!(app.map().camera(), &Camera { mode: CameraMode::Walk, overlays: false, aircraft: Some("kestrel".into()) });

    let _ = run_chrome(&mut chrome, &app, None, Vec::new());
    let click_overlays = click_node(&chrome, OVERLAYS);
    let acts = run_chrome(&mut chrome, &app, None, vec![click_overlays]);
    let effects = apply_acts(&mut app, acts);
    let g3 = effects
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Map(MapSurface::Page, MapEffect::Configure { generation, camera, .. }) => {
                assert_eq!(camera, &Camera { mode: CameraMode::Walk, overlays: true, aircraft: Some("kestrel".into()) });
                Some(*generation)
            }
            _ => None,
        })
        .expect("Overlays toggle emits Configure while staying in Walk");
    assert!(g3 > g2);

    let escaped = app.step(AppEvent::Map(MapSurface::Page, MapEvent::Changed { token, generation: g3, change: ViewerChange::Camera { mode: CameraMode::Map, overlays: true } }));
    assert_eq!(escaped, Outcome::none(), "viewer Escape back to Map syncs cleanly");
    assert_eq!(app.map().camera(), &Camera { mode: CameraMode::Map, overlays: true, aircraft: Some("kestrel".into()) });

    let _ = run_chrome(&mut chrome, &app, None, Vec::new());
    assert!(button_id(&chrome, OVERLAYS).is_none(), "returning to Map hides Overlays");
}

#[test]
fn occupation_starts_in_resistance_mode_and_keeps_the_campaign_map_choice_separate() {
    app_shell::install();
    let (mut app, _, _) = ready_map_app();
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Mode("terrain".into())));
    app.step(AppEvent::Pages(PagesEvent::Show(app_state::layout::PageId("occupation".into()))));
    app.step(AppEvent::Go(Location::Analytics));
    let tile = app.map_place().unwrap();
    assert!(matches!(tile, MapSurface::Widget(_)));
    assert_eq!(app.map_options().map_mode.as_deref(), Some("resistance"));
    app.step(AppEvent::Map(tile, MapEvent::Mode("compliance".into())));
    app.step(AppEvent::Go(Location::Map));
    assert_eq!(app.map_options().map_mode.as_deref(), Some("terrain"));
    app.step(AppEvent::Go(Location::Analytics));
    assert_eq!(app.map_options().map_mode.as_deref(), Some("compliance"));
}

fn camera_mode_and_overlays_work_while_paused_and_while_playing_without_disrupting_the_clock() {
    app_shell::install();
    let (mut app, token, _) = ready_map_app();
    app.step(AppEvent::Playback(PlaybackEvent::Seek(0)));
    let initial = app.sample().expect("open campaign has a sample");
    assert!(!initial.playing);

    let base_camera = app.map().camera().clone();
    assert!(app.step(AppEvent::Map(MapSurface::Page, MapEvent::Camera(base_camera.with_mode(CameraMode::Fly)))).applied());
    let after_paused = app.sample().unwrap();
    assert!(!after_paused.playing && after_paused.position == initial.position);

    assert!(app.step(AppEvent::Playback(PlaybackEvent::Play)).applied());
    app.step(AppEvent::Tick(0.25));
    let playing_before = app.sample().unwrap();
    assert!(playing_before.playing && playing_before.position > initial.position);

    let fly = app.map().camera().clone();
    assert!(app.step(AppEvent::Map(MapSurface::Page, MapEvent::Camera(fly.with_overlays(true)))).applied());
    let generation = app.map().generation();
    assert!(app.step(AppEvent::Map(MapSurface::Page, MapEvent::Changed { token, generation, change: ViewerChange::Camera { mode: CameraMode::Walk, overlays: true } })).applied());
    app.step(AppEvent::Tick(0.25));
    let playing_after = app.sample().unwrap();
    assert!(playing_after.playing && playing_after.position > playing_before.position, "camera mode switches never pause or rewind the clock");
}

fn recapture_succeeds_after_escape_after_popover_refusal_and_after_window_focus_loss() {
    app_shell::install();
    let (mut app, _, _) = ready_map_app();
    let fly = app.map().camera().with_mode(CameraMode::Fly);
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Camera(fly)));
    app.step(AppEvent::Input(InputEvent::Focus(Surface::Map(0))));

    let mut viewer = StubViewerGrab::new();
    let cmd = viewer.capture();
    let effects = viewer.reconcile(&mut app, cmd, false, true);
    assert_eq!(effects, vec![AppEffect::Input(InputEffect::Grab(true))]);
    assert_eq!(app.input().grab(), Some(Surface::Map(0)));

    let cmd = viewer.escape();
    let effects = viewer.reconcile(&mut app, cmd, false, true);
    assert_eq!(effects, vec![AppEffect::Input(InputEffect::Grab(false))]);
    assert!(app.input().grab().is_none());

    let cmd = viewer.capture();
    let effects = viewer.reconcile(&mut app, cmd, false, true);
    assert_eq!(effects, vec![AppEffect::Input(InputEffect::Grab(true))], "recapture after Escape works");

    let effects = viewer.reconcile(&mut app, None, true, true);
    assert_eq!(effects, vec![AppEffect::Input(InputEffect::Grab(false))], "opening a popover releases grab");
    assert!(!viewer.pointer_grabbed, "reconciliation clears viewer grab state");

    let refused_cmd = viewer.capture();
    let effects = viewer.reconcile(&mut app, refused_cmd, true, true);
    assert!(effects.is_empty() && app.input().grab().is_none(), "capture asked while popover is open is refused");
    assert!(!viewer.pointer_grabbed, "refused grab resets viewer state so next click can ask again");

    let recapture_cmd = viewer.capture();
    assert_eq!(recapture_cmd, Some(true), "closing popover lets viewer emit a fresh grab request");
    let effects = viewer.reconcile(&mut app, recapture_cmd, false, true);
    assert_eq!(effects, vec![AppEffect::Input(InputEffect::Grab(true))]);
    assert_eq!(app.input().grab(), Some(Surface::Map(0)));

    let blur = app.step(AppEvent::Input(InputEvent::FocusLost)).effects();
    assert_eq!(blur, vec![AppEffect::Input(InputEffect::Grab(false))]);
    viewer.release_input();
    let after_focus = viewer.capture();
    let effects = viewer.reconcile(&mut app, after_focus, false, true);
    assert_eq!(effects, vec![AppEffect::Input(InputEffect::Grab(true))], "recapture after window focus loss works");
}

fn stale_effects_after_a_page_switch_never_grab_or_clobber_the_map() {
    app_shell::install();
    let mut chrome = offscreen_chrome();
    let (mut app, token, _) = ready_map_app();
    let fly = app.map().camera().with_mode(CameraMode::Fly);
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Camera(fly)));
    let generation = app.map().generation();
    app.step(AppEvent::Input(InputEvent::Focus(Surface::Map(0))));
    app.step(AppEvent::Input(InputEvent::Grab { surface: Surface::Map(0), on: true }));
    assert_eq!(app.input().grab(), Some(Surface::Map(0)));

    let left = app.step(AppEvent::Go(Location::Analytics)).effects();
    assert!(left.contains(&AppEffect::Input(InputEffect::Grab(false))), "leaving Map releases grab");
    assert!(app.input().grab().is_none());

    let _ = run_chrome(&mut chrome, &app, None, Vec::new());
    assert!(button_id(&chrome, FLY).is_none(), "Camera control is not shown on Analytics");

    assert_eq!(
        app.step(AppEvent::Input(InputEvent::Grab { surface: Surface::Map(0), on: true })),
        Outcome::Ignored(Ignored::NotNow),
        "a late grab request after switching to Analytics is refused"
    );
    assert_eq!(
        app.step(AppEvent::Map(MapSurface::Page, MapEvent::Changed { token, generation: generation - 1, change: ViewerChange::Camera { mode: CameraMode::Map, overlays: false } })),
        Outcome::Ignored(Ignored::Stale),
        "a stale viewer report after switching pages is refused"
    );
    assert_eq!(app.map().camera().mode, CameraMode::Fly);

    let back = app.step(AppEvent::Go(Location::Map)).effects();
    assert!(app.input().grab().is_none(), "returning to Map does not auto-grab");
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Created { token: remade(&back) }));
    let regrab = app.step(AppEvent::Input(InputEvent::Grab { surface: Surface::Map(0), on: true })).effects();
    assert_eq!(regrab, vec![AppEffect::Input(InputEffect::Grab(true))]);
}

fn opening_a_dialog_while_flying_releases_grab_and_closing_allows_recapture() {
    app_shell::install();
    let mut chrome = offscreen_chrome();
    let (mut app, _, _) = ready_map_app();
    app.step(AppEvent::Go(Location::Analytics));
    app.step(AppEvent::Pages(PagesEvent::Edit));
    let first = app.pages().placements()[0].id;
    app.step(AppEvent::Pages(PagesEvent::Remove(first)));
    let back = app.step(AppEvent::Go(Location::Map)).effects();
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Created { token: remade(&back) }));

    let fly = app.map().camera().with_mode(CameraMode::Fly);
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Camera(fly)));
    app.step(AppEvent::Input(InputEvent::Focus(Surface::Map(0))));

    let mut viewer = StubViewerGrab::new();
    let cmd = viewer.capture();
    assert_eq!(viewer.reconcile(&mut app, cmd, false, true), vec![AppEffect::Input(InputEffect::Grab(true))]);

    app.step(AppEvent::Leave(Leave::Close));
    let keep = app.prompt().expect("unsaved close opens a modal dialog while on Map").keep;
    assert!(matches!(app.leaving(), Leaving::Asking { .. }));
    let _ = run_chrome(&mut chrome, &app, None, Vec::new());
    assert!(button_id(&chrome, keep).is_some(), "the leave dialog is drawn on screen");

    let covered = app.prompt().is_some();
    let effects = viewer.reconcile(&mut app, None, covered, true);
    assert_eq!(effects, vec![AppEffect::Input(InputEffect::Grab(false))], "opening the leave dialog releases cursor grab");
    assert!(!viewer.pointer_grabbed && app.input().grab().is_none());

    let click_stay = click_node(&chrome, keep);
    let acts = run_chrome(&mut chrome, &app, None, vec![click_stay]);
    apply_acts(&mut app, acts);
    assert_eq!(app.leaving(), &Leaving::Staying);
    assert!(app.prompt().is_none());

    let technical = "The recording D:/Games/Strategy/Campaigns/BattlePlan/Recordings/AVeryLongCampaignNameWithNoSpacesAtAll_1936_to_1948.battleplan isn’t there any more.";
    let shown = app_shell::components::Status::failed("Recording Not Found").reason("The file was moved, renamed or deleted.").details(technical);
    let detail = FailureDetail::of(&shown).expect("a failure with technical text has details");
    let _ = run_chrome(&mut chrome, &app, Some(&detail), Vec::new());
    assert!(button_id(&chrome, app_shell::chrome::CLOSE_DETAILS).is_some(), "failure details modal is drawn");
    let tree = chrome.tree();
    let text = |node: &app_shell::chrome::A11y| node.label.clone().or_else(|| node.value.clone());
    assert!(tree.iter().any(|node| node.role == "Alert" && text(node).as_deref() == Some("Recording Not Found")), "the modal leads with the failure as an alert");
    for shown in ["The file was moved, renamed or deleted.", technical] {
        assert!(tree.iter().any(|node| text(node).as_deref() == Some(shown)), "the modal shows {shown:?}");
    }
    let copy = click_node(&chrome, app_shell::chrome::COPY_DETAILS);
    let copied = run_chrome(&mut chrome, &app, Some(&detail), vec![copy]);
    assert!(copied.contains(&Act::CopyText(technical.into())), "Copy Details copies the whole technical text: {copied:?}");
    let width = |text: &str| text.chars().count() as f32 * 7.0;
    let lines = app_shell::menu::layout::mono_lines(technical, true, 280.0, &width);
    assert!(lines.iter().all(|line| width(line) <= 280.0), "no line of the details is wider than its box, so none is cut short: {lines:?}");
    assert_eq!(lines.concat().replace(' ', ""), technical.replace(' ', ""), "wrapping loses no character of the details");
    assert!(lines.iter().any(|line| line.ends_with("Recordings/")), "a long path breaks after a separator: {lines:?}");
    let cmd = viewer.capture();
    let effects = viewer.reconcile(&mut app, cmd, true, true);
    assert!(effects.is_empty() && app.input().grab().is_none() && !viewer.pointer_grabbed, "grab stays refused while failure details modal is open");

    let cmd = viewer.capture();
    assert_eq!(viewer.reconcile(&mut app, cmd, false, true), vec![AppEffect::Input(InputEffect::Grab(true))], "closing dialogs lets Fly recapture the cursor");
}

fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
}

fn the_map_settings_popover_holds_the_seven_switches_and_all_map_settings_and_writes_the_one_global_setting() {
    app_shell::install();
    use app_shell::map_gear::{ALL_MAP_SETTINGS, FOG_OF_WAR, MAP_SETTINGS};
    use app_state::map::ViewerOptions;
    use app_state::map_settings::MapChange;
    let mut chrome = offscreen_chrome();
    let (mut app, token, generation) = ready_map_app();
    let picked = ViewerOptions { map_mode: Some("terrain".into()), map_mode_slots: vec!["terrain".into()], ..ViewerOptions::default() };
    assert!(app.step(AppEvent::Map(MapSurface::Page, MapEvent::Changed { token, generation, change: ViewerChange::Options(picked.clone()) })).applied());
    let _ = run_chrome(&mut chrome, &app, None, Vec::new());
    let gear = click_node(&chrome, MAP_SETTINGS);
    let opened = run_chrome(&mut chrome, &app, None, vec![gear]);
    assert!(opened.is_empty(), "opening the popover changes nothing: {opened:?}");
    let _ = run_chrome(&mut chrome, &app, None, Vec::new());
    let switches: Vec<String> = chrome.tree().into_iter().filter(|node| node.role == "Switch").filter_map(|node| node.label).collect();
    assert_eq!(
        switches,
        [FOG_OF_WAR, "Day/Night Cycle", "Weather Effects", "Country Names", "City Names", "Battle Plans", "NATO Counters", "Match The Game’s Map Scale"],
        "exactly the eight switches, in order"
    );
    assert!(node_by_label(&chrome, "Map Interface Scale").is_some(), "Map Interface Scale slider is shown");
    assert!(button_id(&chrome, ALL_MAP_SETTINGS).is_some(), "then All Map Settings");
    for gone in ["Anti-aliasing", "Counters Shown For", "Advanced", "Sound", "Visual Mods", "Shadows"] {
        assert!(node_by_label(&chrome, gone).is_none(), "{gone} lives only in Settings › Map");
    }
    let fog = chrome.tree().into_iter().find(|node| node.role == "Switch" && node.label.as_deref() == Some(FOG_OF_WAR)).map(|node| node.id).expect("Fog Of War");
    let click = egui::Event::AccessKitActionRequest(ActionRequest { action: Action::Click, target_tree: TreeId::ROOT, target_node: fog, data: None });
    let acts = run_chrome(&mut chrome, &app, None, vec![click]);
    assert_eq!(map_choices(&acts), vec![MapChange::Fog(false)], "the switch acts at once");
    apply_acts(&mut app, acts);
    assert!(!app.settings().value().map.fog, "the popover writes the same global value as Settings › Map");
    assert_eq!(app.map_options(), ViewerOptions { fog: false, ..picked }, "and the map is given it without losing its picked mode");
    let _ = run_chrome(&mut chrome, &app, None, Vec::new());
    assert!(app.settings().value().map.map_scale.is_some(), "map scale starts manual by default");
    let match_scale = chrome.tree().into_iter().find(|node| node.role == "Switch" && node.label.as_deref() == Some("Match The Game’s Map Scale")).map(|node| node.id).expect("Match The Game’s Map Scale");
    let toggle_scale = egui::Event::AccessKitActionRequest(ActionRequest { action: Action::Click, target_tree: TreeId::ROOT, target_node: match_scale, data: None });
    let scale_acts = run_chrome(&mut chrome, &app, None, vec![toggle_scale]);
    apply_acts(&mut app, scale_acts);
    assert!(app.settings().value().map.map_scale.is_none(), "turning on Match The Game’s Map Scale follows the game");
    let _ = run_chrome(&mut chrome, &app, None, Vec::new());
    let match_scale = chrome.tree().into_iter().find(|node| node.role == "Switch" && node.label.as_deref() == Some("Match The Game’s Map Scale")).map(|node| node.id).expect("Match The Game’s Map Scale");
    let toggle_scale = egui::Event::AccessKitActionRequest(ActionRequest { action: Action::Click, target_tree: TreeId::ROOT, target_node: match_scale, data: None });
    let scale_acts = run_chrome(&mut chrome, &app, None, vec![toggle_scale]);
    apply_acts(&mut app, scale_acts);
    assert!(app.settings().value().map.map_scale.is_some(), "turning off Match The Game’s Map Scale restores manual scale");
    let _ = run_chrome(&mut chrome, &app, None, Vec::new());
    assert!(button_id(&chrome, ALL_MAP_SETTINGS).is_some(), "the popover stays open after a switch");
    let all = click_node(&chrome, ALL_MAP_SETTINGS);
    let acts = run_chrome(&mut chrome, &app, None, vec![all]);
    assert!(acts.iter().any(|act| matches!(act, Act::App(event) if **event == AppEvent::Go(Location::Settings(app_state::app::Section::Map(app_state::app::MapPage::Graphics))))), "All Map Settings opens Settings on Map: {acts:?}");
    let _ = run_chrome(&mut chrome, &app, None, Vec::new());
    assert!(button_id(&chrome, ALL_MAP_SETTINGS).is_none(), "and closes the popover");
}

fn keys_move_and_toggle_in_the_map_settings_popover_and_esc_hands_focus_back_to_the_gear() {
    app_shell::install();
    use app_shell::map_gear::{FOG_OF_WAR, MAP_SETTINGS};
    use app_state::map_settings::{MapChange, Switch};
    let mut chrome = offscreen_chrome();
    let (app, _, _) = ready_map_app();
    let _ = run_chrome(&mut chrome, &app, None, Vec::new());
    let gear = button_id(&chrome, MAP_SETTINGS).expect("the gear");
    let focus = egui::Event::AccessKitActionRequest(ActionRequest { action: Action::Focus, target_tree: TreeId::ROOT, target_node: gear, data: None });
    let _ = run_chrome(&mut chrome, &app, None, vec![focus]);
    let _ = run_chrome(&mut chrome, &app, None, vec![key(egui::Key::Enter)]);
    let _ = run_chrome(&mut chrome, &app, None, Vec::new());
    let focused = |chrome: &Chrome| chrome.tree().into_iter().find(|node| node.focused).and_then(|node| node.label);
    assert_eq!(focused(&chrome).as_deref(), Some(FOG_OF_WAR), "a popover opened by keys starts on its first row");
    let _ = run_chrome(&mut chrome, &app, None, vec![key(egui::Key::ArrowDown)]);
    let _ = run_chrome(&mut chrome, &app, None, Vec::new());
    assert_eq!(focused(&chrome).as_deref(), Some("Day/Night Cycle"), "↓ moves to the next row");
    let acts = run_chrome(&mut chrome, &app, None, vec![key(egui::Key::Space)]);
    assert_eq!(map_choices(&acts), vec![MapChange::Switch(Switch::DayNight, Some(false))], "Space toggles the focused switch");
    let _ = run_chrome(&mut chrome, &app, None, vec![key(egui::Key::ArrowUp)]);
    let _ = run_chrome(&mut chrome, &app, None, Vec::new());
    assert_eq!(focused(&chrome).as_deref(), Some(FOG_OF_WAR), "↑ moves back");
    let _ = run_chrome(&mut chrome, &app, None, vec![key(egui::Key::Escape)]);
    let _ = run_chrome(&mut chrome, &app, None, Vec::new());
    let _ = run_chrome(&mut chrome, &app, None, Vec::new());
    assert!(node_by_label(&chrome, FOG_OF_WAR).is_none(), "Esc closes the popover");
    assert_eq!(focused(&chrome).as_deref(), Some(MAP_SETTINGS), "and returns focus to the gear");
}

#[test]
fn a_hover_card_is_measured_again_only_when_something_in_it_changes() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use app_shell::components::{CardPlace, tooltip};
    use scene_marks::{ShapedText, TextMeasure};
    use scene_style::TypeStyle;
    use widget_core::{TipRow, TipValue, Tooltip};

    struct Counted(&'static scene_text::TextSystem, Arc<AtomicUsize>);

    impl TextMeasure for Counted {
        fn shape(&self, text: &str, style: &TypeStyle, max_width: Option<f32>) -> ShapedText {
            self.1.fetch_add(1, Ordering::Relaxed);
            self.0.shape(text, style, max_width)
        }

        fn width(&self, text: &str, style: &TypeStyle) -> f32 {
            self.1.fetch_add(1, Ordering::Relaxed);
            self.0.width(text, style)
        }
    }

    app_shell::install();
    let asked = Arc::new(AtomicUsize::new(0));
    let restyle = |chrome: &mut Chrome, (mode, scale): (Mode, f32)| {
        let scale = Scale::new(scale).unwrap();
        chrome.restyle(&Tokens::resolve(Theme::built_in(mode), scale), &FamilyStyles::at(scale), true);
    };
    let window = |look: (Mode, f32)| {
        let mut chrome = offscreen_chrome();
        chrome.measure_with(Arc::new(Counted(bundled_text(), Arc::clone(&asked))));
        restyle(&mut chrome, look);
        chrome
    };
    let within = egui::Rect::from_min_max(egui::pos2(10.0, 10.0), egui::pos2(1190.0, 890.0));
    let row = egui::Rect::from_min_max(egui::pos2(20.0, 180.0), egui::pos2(220.0, 204.0));
    let draw = |chrome: &Chrome, tip: &Tooltip, size: egui::Vec2, anchor: egui::Rect, pointer: egui::Pos2| {
        let screen = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
        let place = CardPlace { anchor, within, hole: None, label: None };
        let mut output = chrome.context().run_ui(screen, |ui| tooltip(ui.ctx(), chrome.kit(), egui::Id::new("counted card"), tip, place, Some(pointer)));
        output.textures_delta.clear();
        let sheets = app_shell::menu::sheets(chrome.context());
        assert_eq!(sheets.len(), 1, "one card is drawn");
        (sheets[0].laid.items.clone(), sheets[0].laid.size, sheets[0].origin)
    };
    let settled = |chrome: &Chrome, tip: &Tooltip, size: egui::Vec2, anchor: egui::Rect, pointer: egui::Pos2| {
        draw(chrome, tip, size, anchor, pointer);
        draw(chrome, tip, size, anchor, pointer)
    };
    let line = |name: String, value: String| TipRow::new(name, TipValue::Figure(value));
    let marked = scene_marks::Rect::new(20.0, 180.0, 220.0, 204.0);
    let card = |unit: &str, hour: i32, amount: u32| Tooltip::new(format!("{unit} In The Field"), Some(hour), (0..12).map(|at| line(format!("{unit} Of The Army Number {at}"), format!("{},{amount}00", at + 1))).collect(), marked);

    let mut chrome = window((Mode::Dark, 1.0));
    let mut size = egui::vec2(1200.0, 900.0);
    let names = Tooltip::naming_all((0..200).map(|at| line(format!("Hidden Column {at}"), String::new())).collect(), marked);
    for tip in [names, card("Divisions", 60_759_360, 5)] {
        settled(&chrome, &tip, size, row, row.center());
        let before = asked.load(Ordering::Relaxed);
        for frame in 0..60_u8 {
            draw(&chrome, &tip, size, row, egui::pos2(24.0 + f32::from(frame) * 3.0, 190.0));
        }
        assert_eq!(asked.load(Ordering::Relaxed) - before, 0, "texts measured in 60 frames of a mouse moving along one row, for a card of {} rows", tip.rows.len());
    }

    let mut look = (Mode::Dark, 1.0);
    let mut tip = card("Divisions", 60_759_360, 5);
    let mut shown = settled(&chrome, &tip, size, row, row.center());
    for what in ["a figure", "the hour", "the language", "the window's width", "the window's height", "the scale", "the theme", "the typeface"] {
        match what {
            "a figure" => tip = card("Divisions", 60_759_360, 6),
            "the hour" => tip = card("Divisions", 60_759_367, 6),
            "the language" => tip = card("Divisionen", 60_759_367, 6),
            "the window's width" => size.x = 240.0,
            "the window's height" => size.y = 200.0,
            "the scale" => look.1 = 1.5,
            "the theme" => look.0 = Mode::Light,
            _ => chrome.refont(&Default::default()),
        }
        if matches!(what, "the scale" | "the theme") {
            restyle(&mut chrome, look);
        }
        let before = asked.load(Ordering::Relaxed);
        let kept = settled(&chrome, &tip, size, row, row.center());
        assert!(asked.load(Ordering::Relaxed) > before, "{what} changed, and nothing was measured");
        assert_eq!(kept, settled(&window(look), &tip, size, row, row.center()), "{what} changed, and the card differs from one a new window draws");
        assert_eq!(shown == kept, matches!(what, "the theme" | "the typeface"), "{what} changed, and this is the card from before");
        shown = kept;
    }

    let (chrome, size) = (window((Mode::Dark, 1.0)), egui::vec2(1200.0, 900.0));
    let column = egui::Rect::from_min_max(egui::pos2(100.0, 100.0), egui::pos2(110.0, 400.0));
    let (inside, above) = (egui::pos2(105.0, 200.0), egui::pos2(105.0, 60.0));
    let (wide, narrow) = (card("Divisions", 60_759_360, 66), card("Divisions", 60_759_360, 6));
    let (_, widest, _) = settled(&chrome, &wide, size, column, inside);
    let (_, held, _) = settled(&chrome, &narrow, size, column, inside);
    assert_eq!(held.0, widest.0, "a card along a chart keeps its width for a slightly narrower one");
    let left = settled(&chrome, &narrow, size, column, above);
    assert!(left.1.0 < held.0, "and gives it up when the mouse leaves the column");
    assert_eq!(left, settled(&window((Mode::Dark, 1.0)), &narrow, size, column, above), "as in a new window");
}

#[test]
fn closing_a_menu_releases_focus_and_reopening_reverses_the_fade() {
    app_shell::install();
    use app_shell::map_gear::{FOG_OF_WAR, MAP_SETTINGS, popover_id};

    let mut chrome = offscreen_chrome();
    let (app, _, _) = ready_map_app();
    let opacity = |chrome: &Chrome| chrome.menus().iter().find(|s| s.id == popover_id()).map(|s| s.opacity);
    run_chrome(&mut chrome, &app, None, Vec::new());
    let gear = click_node(&chrome, MAP_SETTINGS);
    run_chrome(&mut chrome, &app, None, vec![gear]);
    run_chrome(&mut chrome, &app, None, Vec::new());
    let opening = opacity(&chrome).expect("opening the settings menu");
    assert!(opening > 0.0 && opening < 1.0);
    run_chrome(&mut chrome, &app, None, vec![key(egui::Key::Escape)]);
    run_chrome(&mut chrome, &app, None, Vec::new());
    assert!(node_by_label(&chrome, FOG_OF_WAR).is_none());
    let fading = opacity(&chrome).expect("the closed menu still paints");
    assert!(fading > 0.0 && fading < 1.0);
    let gear = click_node(&chrome, MAP_SETTINGS);
    run_chrome(&mut chrome, &app, None, vec![gear]);
    assert!(opacity(&chrome).is_some_and(|value| value >= fading));
    assert_eq!(chrome.menus().iter().filter(|s| s.id == popover_id()).count(), 1);

    let scale = Scale::new(1.0).unwrap();
    chrome.restyle(&Tokens::resolve(Theme::built_in(Mode::Dark), scale), &FamilyStyles::at(scale), true);
    run_chrome(&mut chrome, &app, None, Vec::new());
    assert_eq!(opacity(&chrome), Some(1.0));
    run_chrome(&mut chrome, &app, None, vec![key(egui::Key::Escape)]);
    run_chrome(&mut chrome, &app, None, Vec::new());
    assert_eq!(opacity(&chrome), None);
}

fn node_by_label(chrome: &Chrome, label: &str) -> Option<NodeId> {
    chrome.tree().into_iter().find(|node| node.label.as_deref() == Some(label) && node.role != "Label").map(|node| node.id)
}

fn click_label(chrome: &Chrome, label: &str) -> egui::Event {
    let target_node = node_by_label(chrome, label).unwrap_or_else(|| panic!("missing control {label}"));
    egui::Event::AccessKitActionRequest(ActionRequest { action: Action::Click, target_tree: TreeId::ROOT, target_node, data: None })
}

fn map_choices(acts: &[Act]) -> Vec<app_state::map_settings::MapChange> {
    acts.iter()
        .filter_map(|act| match act {
            Act::App(event) => match &**event {
                AppEvent::MapChoice(change) => Some(change.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn a_map_setting_that_fails_to_save_names_itself_on_the_settings_page_and_try_again_writes_it_again() {
    app_shell::install();
    use app_state::document::SaveEvent;
    use app_state::map_settings::{MapChange, Switch};
    let (mut app, _, _) = ready_map_app();
    app.step(AppEvent::Go(Location::Settings(app_state::app::Section::Map(app_state::app::MapPage::Graphics))));
    let mut chrome = offscreen_chrome();
    run_chrome(&mut chrome, &app, None, Vec::new());
    let shadows = click_label(&chrome, "Shadows");
    let acts = run_chrome(&mut chrome, &app, None, vec![shadows]);
    assert_eq!(map_choices(&acts), vec![MapChange::Switch(Switch::Shadows, Some(false))]);
    let token = apply_acts(&mut app, acts)
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Settings(app_state::document::SaveEffect::Write { token, .. }) => Some(*token),
            _ => None,
        })
        .expect("the choice is written");
    app.step(AppEvent::SettingsWrite(SaveEvent::NotWritten(token, "Access is denied.".into())));
    run_chrome(&mut chrome, &app, None, Vec::new());
    assert_eq!(app_shell::map_rows::failure_text(&app.map_write()).as_deref(), Some("Couldn’t save your change to shadows."), "the failure names the setting, and its cause is kept for Details");
    let retry = click_node(&chrome, app_shell::chrome::TRY_AGAIN);
    let acts = run_chrome(&mut chrome, &app, None, vec![retry]);
    assert!(acts.iter().any(|act| matches!(act, Act::App(event) if **event == AppEvent::SettingsWrite(SaveEvent::Retry))), "Try again writes the settings again");
}

fn the_playback_strip_mutes_and_unmutes_the_map() {
    app_shell::install();
    let (mut app, _, _) = ready_map_app();
    let mut chrome = offscreen_chrome();
    assert!(app.settings().value().map.muted, "the page map starts muted");
    run_chrome(&mut chrome, &app, None, Vec::new());
    let unmute = click_node(&chrome, app_shell::chrome::UNMUTE);
    let acts = run_chrome(&mut chrome, &app, None, vec![unmute]);
    apply_acts(&mut app, acts);
    assert!(!app.settings().value().map.muted);
    run_chrome(&mut chrome, &app, None, Vec::new());
    let mute = click_node(&chrome, app_shell::chrome::MUTE);
    let acts = run_chrome(&mut chrome, &app, None, vec![mute]);
    apply_acts(&mut app, acts);
    assert!(app.settings().value().map.muted);
}

fn labelled(chrome: &Chrome, text: &str) -> bool {
    chrome.tree().iter().any(|node| node.label.as_deref() == Some(text) || node.value.as_deref() == Some(text))
}

fn the_map_page_pop_out_controls_open_move_retry_restart_and_bring_back_the_one_map_and_the_page_reads_as_a_plate() {
    app_shell::install();
    use app_shell::map::{BRING_BACK, IN_POPOUT, NEXT_MONITOR, POP_OUT, RESTART};
    use app_state::map::{PopOutEffect, PopOutEvent};
    let (mut app, map, _) = ready_map_app();
    let mut chrome = offscreen_chrome();
    run_chrome(&mut chrome, &app, None, Vec::new());
    assert!(button_id(&chrome, NEXT_MONITOR).is_none() && button_id(&chrome, BRING_BACK).is_none(), "no pop-out controls before there is a pop-out");
    let click = click_node(&chrome, POP_OUT);
    let acts = run_chrome(&mut chrome, &app, None, vec![click]);
    let effects = apply_acts(&mut app, acts);
    let token = effects.iter().find_map(|e| match e { AppEffect::PopOut(PopOutEffect::Make { token }) => Some(*token), _ => None }).unwrap_or_else(|| panic!("Pop out map asks for the window: {effects:?}"));
    assert!(!effects.iter().any(|e| matches!(e, AppEffect::Map(_, MapEffect::Create { .. }))), "popping out makes no second map: {effects:?}");
    app.step(AppEvent::PopOut(PopOutEvent::Made { token }));
    run_chrome(&mut chrome, &app, None, Vec::new());
    assert!(labelled(&chrome, IN_POPOUT), "the Map page names where the map is");
    assert!(button_id(&chrome, BRING_BACK).is_some(), "with its one control");
    assert!(button_id(&chrome, NEXT_MONITOR).is_none(), "the main bar no longer offers Move To Next Monitor: the pop-out's own bar does");
    assert!(button_id(&chrome, POP_OUT).is_none(), "the top bar's pop-out button is pressed and reads Bring Map Back");
    assert!(chrome.tree().iter().any(|node| node.label.as_deref() == Some(BRING_BACK) && node.role == "Button" && node.value.is_none()), "{:?}", chrome.tree());
    assert!(button_id(&chrome, FLY).is_some(), "the camera control targets the one map, now in the pop-out");
    let click = click_node(&chrome, FLY);
    let acts = run_chrome(&mut chrome, &app, None, vec![click]);
    let flying = apply_acts(&mut app, acts);
    assert!(flying.iter().any(|e| matches!(e, AppEffect::Map(_, MapEffect::Configure { camera, .. }) if camera.mode == CameraMode::Fly)), "{flying:?}");
    app.step(AppEvent::Map(MapSurface::PopOut, MapEvent::Stopped { token: map, why: "Lost.".into() }));
    run_chrome(&mut chrome, &app, None, Vec::new());
    let click = click_node(&chrome, RESTART);
    let acts = run_chrome(&mut chrome, &app, None, vec![click]);
    let restarted = apply_acts(&mut app, acts);
    assert_eq!(restarted.iter().filter(|e| matches!(e, AppEffect::Map(_, MapEffect::Create { .. }))).count(), 1, "Restart map makes the one map again: {restarted:?}");
    run_chrome(&mut chrome, &app, None, Vec::new());
    let click = click_node(&chrome, BRING_BACK);
    let acts = run_chrome(&mut chrome, &app, None, vec![click]);
    let back = apply_acts(&mut app, acts);
    assert!(back.contains(&AppEffect::PopOut(PopOutEffect::Drop { token })), "{back:?}");
    assert_eq!(app.map_place(), Some(MapSurface::Page));
    run_chrome(&mut chrome, &app, None, Vec::new());
    assert!(!labelled(&chrome, IN_POPOUT) && button_id(&chrome, POP_OUT).is_some(), "the map plays on the Map page again");
    for (borrow, place) in [(Borrow::Read, MapSurface::Page), (Borrow::Show, MapSurface::Battle), (Borrow::None, MapSurface::Page)] {
        let effects = app.step(AppEvent::MapBorrowed(borrow)).effects();
        assert_eq!(app.map_place(), Some(place), "a battle that only reads from the map leaves it on the page");
        assert!(!effects.iter().any(|e| matches!(e, AppEffect::Map(_, MapEffect::Create { .. } | MapEffect::Destroy { .. }))), "and none makes another map: {effects:?}");
        run_chrome(&mut chrome, &app, None, Vec::new());
        assert_eq!(labelled(&chrome, app_shell::map::IN_BATTLE), place == MapSurface::Battle);
    }
}

fn playing_page(entries: usize, added_pages: usize) -> App {
    let start = Start {
        catalogue: app_shell::catalogue::build(),
        pages: Restored::Missing,
        settings: Restored::Missing,
        session: Folders { recordings: Some(PathBuf::from("/recordings")), ..Folders::default() },
        set_aside: Folders::default(),
        notes: Restored::Missing,
        simulator: Restored::Missing,
        updates_off: Some("test".into()),
        content_ready: true,
        launch: None,
        paths: PathSyntax::Unix,
        grid: GridMetrics { row: 48.0, gap: 8.0, least: 300.0 },
    };
    let (mut app, started) = App::new(start);
    let listing = started
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Library(LibraryEffect::List { token, .. }) => Some(*token),
            _ => None,
        })
        .expect("the library folder is listed");
    let listed = (0..entries).map(|at| Entry { id: RecordingId(format!("campaign-{at}")), path: PathBuf::from(format!("/recordings/campaign-{at}.battleplan")), name: format!("Campaign {at}"), unread: None }).collect();
    app.step(AppEvent::Library(LibraryEvent::Listed { token: listing, reading: Default::default(), shelf: Arc::new(app_state::library::Shelf::new(listed, Path::new("/recordings"))) }));
    let loaded = app.step(AppEvent::Load(PathBuf::from("/recordings/alpha.battleplan"))).effects();
    let (role, token) = loaded
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Campaign(role, CampaignEffect::Open { token, .. }) => Some((*role, *token)),
            _ => None,
        })
        .expect("campaign open effect");
    let mut recording = synthetic_recording("alpha");
    recording.branches[0].extent = Extent { first: 0, last: 8_760 };
    app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording }));
    let first = app.pages().document().pages[0].id.clone();
    for at in 0..added_pages {
        app.step(AppEvent::Pages(PagesEvent::AddPage));
        app.step(AppEvent::Pages(PagesEvent::Name(format!("Added {at}"))));
        app.step(AppEvent::Pages(PagesEvent::Confirm));
    }
    app.step(AppEvent::Pages(PagesEvent::Show(first)));
    app.step(AppEvent::Go(Location::Analytics));
    app.step(AppEvent::Playback(PlaybackEvent::Seek(100)));
    app.step(AppEvent::Playback(PlaybackEvent::Play));
    app
}

fn settled(chrome: &mut Chrome, app: &App) -> app_shell::kept::Work {
    let mut full = chrome.work();
    for _ in 0..12 {
        run_chrome(chrome, app, None, Vec::new());
        if chrome.work().passes == 0 {
            return full;
        }
        full = chrome.work();
    }
    panic!("the chrome never settled: {:?}", chrome.work());
}

fn triangles(painted: &[egui::ClippedPrimitive]) -> Vec<(egui::Rect, egui::TextureId, [egui::epaint::Vertex; 3])> {
    painted
        .iter()
        .flat_map(|clipped| match &clipped.primitive {
            egui::epaint::Primitive::Mesh(mesh) => mesh.indices.chunks(3).map(|at| (clipped.clip_rect, mesh.texture_id, [0, 1, 2].map(|corner| mesh.vertices[at[corner] as usize]))).collect::<Vec<_>>(),
            egui::epaint::Primitive::Callback(_) => Vec::new(),
        })
        .collect()
}

fn a_frame_where_only_the_playhead_moved_redraws_the_date_and_the_cursor_alone_whatever_the_library_and_the_pages_hold() {
    app_shell::install();
    let mut playhead = Vec::new();
    let mut full = Vec::new();
    for (entries, added) in [(5, 0), (500, 0), (5, 11), (500, 11)] {
        let mut chrome = offscreen_chrome();
        let mut app = playing_page(entries, added);
        full.push(settled(&mut chrome, &app));
        let before = app.sample().expect("playing").hour();
        let mut moved = None;
        for _ in 0..240 {
            app.step(AppEvent::Tick(1.0 / 60.0));
            run_chrome(&mut chrome, &app, None, Vec::new());
            assert_eq!(chrome.work().passes, 0, "a playing frame where nothing else changed runs no egui pass ({entries} entries, {added} pages added)");
            if app.sample().expect("playing").hour() != before {
                moved = Some(chrome.work());
                break;
            }
        }
        let moved = moved.expect("the playhead reached the next hour");
        assert_eq!(moved.nodes, 2, "the date's label and the timeline's value are the accessibility sent");
        playhead.push(moved);
        let kept = triangles(chrome.painted());
        run_chrome(&mut chrome, &app, None, vec![egui::Event::PointerGone]);
        assert_eq!(chrome.work().passes, 1, "an input event runs the full pass");
        let drawn = triangles(chrome.painted());
        let first = kept.iter().zip(&drawn).position(|(kept, drawn)| kept != drawn);
        assert!(kept.len() == drawn.len() && first.is_none(), "the kept frame draws what a full pass draws at that hour ({entries} entries, {added} pages added): {} against {} triangles, first difference {first:?}: {:?} against {:?}", kept.len(), drawn.len(), first.and_then(|at| kept.get(at)), first.and_then(|at| drawn.get(at)));
    }
    assert!(playhead.windows(2).all(|pair| pair[0] == pair[1]), "the same work at 5 and 500 library entries and with 11 more pages: {playhead:?}");
    assert_eq!(full[2].tessellated, full[0].tessellated, "the sidebar is drawn as marks, so not even a full pass grows with the pages listed: {full:?}");
    assert!(playhead[0].shaped <= 2 && playhead[0].tessellated * 10 < full[0].tessellated, "{playhead:?} against a full pass {full:?}");
}

fn a_playback_button_keeps_its_hint_when_the_playhead_moves_without_input() {
    app_shell::install();
    let mut chrome = offscreen_chrome();
    let mut app = playing_page(5, 0);
    settled(&mut chrome, &app);
    let pause = chrome
        .tree()
        .into_iter()
        .find(|node| node.role == "Button" && node.label.as_deref() == Some(app_shell::chrome::PAUSE))
        .and_then(|node| node.bounds)
        .expect("the pause button");
    run_chrome(&mut chrome, &app, None, vec![egui::Event::PointerMoved(pause.center())]);
    let hint = chrome.menus().iter().find(|sheet| sheet.layer.order == egui::Order::Tooltip).expect("a hint on hover").id;
    let mut reused = false;
    for _ in 0..30 {
        app.step(AppEvent::Tick(1.0 / 60.0));
        run_chrome(&mut chrome, &app, None, Vec::new());
        reused |= chrome.work().passes == 0;
        assert!(chrome.menus().iter().any(|sheet| sheet.id == hint), "the hint stays visible through playback");
    }
    assert!(reused, "a stationary hint allows the chrome to reuse its frame");
    run_chrome(&mut chrome, &app, None, vec![egui::Event::PointerGone]);
    assert!(!chrome.menus().iter().any(|sheet| sheet.id == hint), "the hint leaves with its pointer");
}

struct Arriving(u64);

impl widget_core::art::ArtAtlas for Arriving {
    fn sprite(&self, _: &str, _: scene_marks::ArtSize) -> Option<scene_marks::ArtId> {
        None
    }

    fn revision(&self) -> u64 {
        self.0
    }
}

fn the_sidebar_and_top_bar_draw_again_as_soon_as_art_arrives_and_not_otherwise() {
    app_shell::install();
    use app_base::chrome_host::{ChromeHost, FramePlane};
    let mut chrome = offscreen_chrome();
    let app = playing_page(5, 0);
    run_chrome(&mut chrome, &app, None, Vec::new());
    let scale = Scale::new(1.0).unwrap();
    let (tokens, styles, text) = (Tokens::resolve(Theme::built_in(Mode::Dark), scale), FamilyStyles::at(scale), scene_text::TextSystem::bundled_only());
    let mut built = |art: u64| {
        let atlas = Arriving(art);
        let cx = widget_core::Ctx::new(&tokens, &styles, &text, 1).with_art(&atlas);
        let frame = ChromeHost::build_frame(&mut chrome, &cx, 0.0, true, 1.0, scene_style::GlassTier::Flat).expect("a laid frame");
        frame.planes.iter().map(|(plane, ..)| *plane).filter(|plane| matches!(plane, FramePlane::Side | FramePlane::Top)).collect::<Vec<_>>()
    };
    assert_eq!(built(1), [FramePlane::Side, FramePlane::Top], "the first frame draws the sidebar and the top bar");
    assert!(built(1).is_empty(), "with nothing changed both are kept");
    assert_eq!(built(2), [FramePlane::Side, FramePlane::Top], "art that arrives, such as the campaign flag, draws both again in the same frame");
}

fn full_screen_enters_from_its_button_and_f11_and_the_overlay_shows_at_the_top_edge_with_exit() {
    app_shell::install();
    use app_shell::chrome::WindowAsk;
    use app_shell::frame::input::{EXIT_FULL_SCREEN, FULL_SCREEN};
    let (app, _, _) = ready_map_app();
    let mut chrome = offscreen_chrome();
    run_chrome(&mut chrome, &app, None, Vec::new());
    let enter = click_node(&chrome, FULL_SCREEN);
    let acts = run_chrome(&mut chrome, &app, None, vec![enter]);
    assert!(acts.contains(&Act::Window(WindowAsk::FullScreen(true))), "the top bar's Full Screen enters: {acts:?}");
    {
        use app_state::keys::{Action, Chord, Key};
        assert!(app.keymap().chords(Action::FullScreen).contains(&Chord::key(Key::F(11))), "F11 is the keymap's Full Screen, which the input machine turns into the window's full-screen ask");
    }
    let mut chrome = offscreen_chrome();
    run_chrome_full(&mut chrome, &app, None, Vec::new(), true);
    assert!(button_id(&chrome, FULL_SCREEN).is_none() && button_id(&chrome, app_shell::map_gear::MAP_SETTINGS).is_none(), "full screen hides the top bar and its tools");
    assert!(button_id(&chrome, EXIT_FULL_SCREEN).is_none(), "the overlay waits for the pointer");
    run_chrome_full(&mut chrome, &app, None, vec![egui::Event::PointerMoved(egui::pos2(640.0, 1.0))], true);
    run_chrome_full(&mut chrome, &app, None, Vec::new(), true);
    run_chrome_full(&mut chrome, &app, None, Vec::new(), true);
    let exit = button_id(&chrome, EXIT_FULL_SCREEN).expect("the top edge brings the overlay with Exit Full Screen");
    for label in [app_shell::chrome::REPLAY, app_shell::map_gear::MAP_SETTINGS, FLY, app_shell::chrome::UNMUTE] {
        assert!(button_id(&chrome, label).is_some(), "the overlay holds {label}");
    }
    assert!(chrome.tree().iter().any(|node| node.role == "Slider" && node.label.as_deref() == Some(app_shell::overlay::CAMPAIGN_TIMELINE)), "and the compact scrubber, a slider named Campaign Timeline");
    assert!(button_id(&chrome, app_shell::map::BRING_BACK).is_none(), "Bring Map Back is only in the pop-out's overlay");
    let steps = chrome.tree().into_iter().find(|node| node.role == "Button" && node.label.as_deref() == Some(app_shell::frame::input::SPEED_LEVELS)).and_then(|node| node.bounds).expect("the overlay holds the transport's five speed steps");
    let last = egui::pos2(steps.right() - steps.width() / 10.0, steps.center().y);
    let press = |pressed| egui::Event::PointerButton { pos: last, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    run_chrome_full(&mut chrome, &app, None, vec![egui::Event::PointerMoved(last), press(true)], true);
    let acts = run_chrome_full(&mut chrome, &app, None, vec![press(false)], true);
    assert!(acts.iter().any(|act| matches!(act, Act::App(event) if matches!(&**event, AppEvent::Speeds(app_state::speeds::SpeedEvent::Level(5))))), "a click on the last step picks the top speed level, as the top bar's steps do: {acts:?}");
    let click = egui::Event::AccessKitActionRequest(ActionRequest { action: Action::Click, target_tree: TreeId::ROOT, target_node: exit, data: None });
    let acts = run_chrome_full(&mut chrome, &app, None, vec![click], true);
    assert!(acts.contains(&Act::Window(WindowAsk::FullScreen(false))), "Exit Full Screen leaves: {acts:?}");
}

fn loading_node(tree: &[app_shell::chrome::A11y]) -> Option<egui::Rect> {
    tree.iter().find(|node| node.role == "ProgressIndicator" && node.label.as_deref() == Some(app_shell::map::LOADING_MAP)).and_then(|node| node.bounds)
}

fn centred(title: egui::Rect, area: egui::Rect) -> bool {
    let c = FamilyStyles::at(Scale::new(1.0).unwrap()).chrome;
    let beside_mark = f32::midpoint(c.menu_icon_size + c.button_gap, 0.0);
    (title.center().x - beside_mark - area.center().x).abs() <= 1.0 && (title.center().y - area.center().y).abs() <= 1.0
}

fn names_parts(tree: &[app_shell::chrome::A11y]) -> bool {
    tree.iter().any(|node| node.label.as_deref().is_some_and(|text| text.contains("Rivers")) || node.value.as_deref().is_some_and(|text| text.contains("Rivers")))
}

fn a_loading_map_shows_its_loading_state_centred_in_the_map_area_with_the_parts_on_hover_and_nothing_in_the_top_bar() {
    app_shell::install();
    let (app, _, _) = ready_map_app();
    let mut chrome = offscreen_chrome();
    let parts = || Some("Rivers, Trees".to_owned());
    let mut out = run_chrome_with(&mut chrome, &app, None, Vec::new(), false, parts(), None);
    for _ in 0..40 {
        out = run_chrome_with(&mut chrome, &app, None, Vec::new(), false, parts(), None);
    }
    let tree = chrome.tree();
    let plate = loading_node(&tree).unwrap_or_else(|| panic!("the loading state is shown: {tree:?}"));
    let map = out.central;
    assert!(centred(plate, map), "the loading state is one compact line at the centre of the map area, its title beside its spinner: {plate:?} in {map:?}");
    assert!(tree.iter().filter(|node| node.label.as_deref() == Some(app_shell::map::LOADING_MAP)).all(|node| node.bounds.is_none_or(|bounds| bounds.top() >= map.top())), "nothing of the loading state is in the top bar: {tree:?}");
    assert!(!names_parts(&tree), "the parts still loading are not shown until the pointer is on the plate");
    let on = plate.center();
    run_chrome_with(&mut chrome, &app, None, vec![egui::Event::PointerMoved(on)], false, parts(), None);
    for _ in 0..3 {
        run_chrome_with(&mut chrome, &app, None, vec![egui::Event::PointerMoved(on + egui::vec2(1.0, 0.0))], false, parts(), None);
    }
    assert!(names_parts(&chrome.tree()), "on hover the plate names the parts still loading");
    for _ in 0..40 {
        run_chrome_with(&mut chrome, &app, None, vec![egui::Event::PointerMoved(egui::pos2(map.left() + 4.0, map.bottom() - 4.0))], false, None, None);
    }
    assert!(loading_node(&chrome.tree()).is_none(), "once loaded the loading state fades out and is gone");
    let mut chrome = offscreen_chrome();
    let mut out = run_chrome_with(&mut chrome, &app, None, Vec::new(), true, parts(), None);
    for _ in 0..40 {
        out = run_chrome_with(&mut chrome, &app, None, Vec::new(), true, parts(), None);
    }
    let plate = loading_node(&chrome.tree()).expect("full screen shows the loading state too");
    assert!(centred(plate, out.central) && out.central.top() <= 0.0, "in full screen it sits at the centre of the screen: {plate:?} in {:?}", out.central);
}

fn a_loading_pop_out_shows_its_loading_state_centred_in_its_map_area_and_nothing_in_its_bar() {
    app_shell::install();
    use app_shell::menu::Kind;
    let (app, _, _) = ready_map_app();
    let map = app.map().state().clone();
    let game = app_shell::map_settings::GameSettings::default();
    let mods = app_shell::map_mods::Mods::default();
    let mut shown = app_shell::chrome::PopOutShown {
        app: &app,
        time: 0.0,
        map: Some(&map),
        loading: Some("Rivers, Trees".into()),
        pane_cut: None,
        access: None,
        ring: None,
        map_inputs: app_shell::map_gear::Inputs { game: &game, countries: &[], mods: &mods, visual_notes: Vec::new() },
        flag: None,
        full_screen: false,
        maximised: false,
    };
    let mut chrome = offscreen_chrome();
    let mut out = chrome.run_popout(&shown, Vec::new(), [1280, 800], (1.0, 1.0), true);
    let mut plate = None;
    for _ in 0..40 {
        shown.time += 1.0 / 60.0;
        out = chrome.run_popout(&shown, Vec::new(), [1280, 800], (1.0, 1.0), true);
        if let Some(update) = out.platform.accesskit_update.as_ref() {
            plate = update.nodes.iter().find(|(_, node)| node.role() == egui::accesskit::Role::ProgressIndicator && node.label().as_deref() == Some(app_shell::map::LOADING_MAP)).and_then(|(_, node)| node.bounds()).or(plate);
        }
    }
    let loading: Vec<_> = chrome.menus().iter().flat_map(|sheet| {
        sheet.laid.items.iter().filter_map(|placed| match &placed.kind {
            Kind::Text { text, .. } if text == app_shell::map::LOADING_MAP => Some(placed.rect.translate(sheet.origin.0, sheet.origin.1)),
            _ => None,
        })
    }).collect();
    assert!(matches!(loading.as_slice(), [title] if title.y0 >= out.central.top()), "one loading label in the map area, clear of the pop-out bar: {loading:?}");
    let plate = plate.expect("the loading state is shown in the pop-out");
    let title = egui::Rect::from_min_max(egui::pos2(plate.x0 as f32, plate.y0 as f32), egui::pos2(plate.x1 as f32, plate.y1 as f32));
    assert!(centred(title, out.central), "the loading state sits at the centre of the pop-out's map area: {plate:?} in {:?}", out.central);
    assert!(plate.y0 as f32 >= out.central.top(), "and never in its bar");
}

fn the_pop_out_handles_header_input_full_screen_and_failure_actions() {
    app_shell::install();
    use app_shell::chrome::WindowAsk;
    use app_state::map::PopOutEvent;
    let (app, _, _) = ready_map_app();
    let map = app.map().state().clone();
    let game = app_shell::map_settings::GameSettings::default();
    let mods = app_shell::map_mods::Mods::default();
    let mut shown = app_shell::chrome::PopOutShown {
        app: &app,
        time: 0.0,
        map: Some(&map),
        loading: None,
        pane_cut: None,
        access: None,
        ring: None,
        map_inputs: app_shell::map_gear::Inputs { game: &game, countries: &[], mods: &mods, visual_notes: Vec::new() },
        flag: None,
        full_screen: false,
        maximised: false,
    };
    let mut chrome = offscreen_chrome();
    for (maximised, expected) in [(false, WindowAsk::Maximise), (true, WindowAsk::Restore)] {
        shown.maximised = maximised;
        shown.time += 1.0;
        let mut frame = |events| {
            shown.time += 1.0 / 144.0;
            chrome.run_popout(&shown, events, [1280, 800], (1.0, 1.0), true)
        };
        frame(Vec::new());
        frame(Vec::new());
        let bar_height = frame(Vec::new()).central.top();
        let pos = egui::pos2(640.0, if maximised { 1.0 } else { bar_height * 0.5 });
        let press = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame(vec![egui::Event::PointerMoved(pos), press(true)]);
        assert!(frame(vec![press(false)]).acts.is_empty());
        for _ in 0..24 {
            frame(Vec::new());
        }
        frame(vec![press(true)]);
        assert_eq!(frame(vec![press(false)]).acts, [Act::Window(expected)], "a header double click at {pos:?}");
        if !maximised {
            let edge = egui::pos2(1278.0, 400.0);
            let down = egui::Event::PointerButton { pos: edge, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE };
            let mut acts = frame(vec![egui::Event::PointerMoved(edge), down]).acts;
            let moved = edge - egui::vec2(24.0, 0.0);
            acts.extend(frame(vec![egui::Event::PointerMoved(moved)]).acts);
            assert_eq!(acts, [Act::Window(WindowAsk::Resize(winit::window::ResizeDirection::East))]);
            frame(vec![egui::Event::PointerButton { pos: moved, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);
        }
    }
    shown.full_screen = true;
    let find = |out: &app_shell::chrome::Out, label: &str| {
        out.platform.accesskit_update.as_ref().and_then(|update| update.nodes.iter().find(|(_, node)| node.role() == egui::accesskit::Role::Button && node.label().as_deref() == Some(label)).map(|(id, _)| *id))
    };
    let click = |target_node| egui::Event::AccessKitActionRequest(ActionRequest { action: Action::Click, target_tree: TreeId::ROOT, target_node, data: None });
    chrome.run_popout(&shown, Vec::new(), [1280, 800], (1.0, 1.0), true);
    let mut back = None;
    for events in [vec![egui::Event::PointerMoved(egui::pos2(640.0, 1.0))], Vec::new(), Vec::new(), Vec::new()] {
        shown.time += 1.0 / 60.0;
        back = find(&chrome.run_popout(&shown, events, [1280, 800], (1.0, 1.0), true), app_shell::map::BRING_BACK).or(back);
    }
    let back = back.expect("the pop-out's full-screen plate holds Bring Map Back");
    let acts = chrome.run_popout(&shown, vec![click(back)], [1280, 800], (1.0, 1.0), true).acts;
    assert!(acts.iter().any(|act| matches!(act, Act::App(event) if matches!(&**event, AppEvent::PopOut(PopOutEvent::Close)))), "Bring Map Back on the plate closes the pop-out and brings the map back: {acts:?}");

    let why = "Map unavailable.\nNo content was found.";
    let failed = app_state::map::MapView::Failed { camera: app.map().camera().clone(), showing: app.map().showing().unwrap().clone(), why: why.to_owned() };
    shown.full_screen = false;
    shown.map = Some(&failed);
    let mut frame = |events| {
        shown.time += 1.0 / 60.0;
        chrome.run_popout(&shown, events, [1280, 800], (1.0, 1.0), true)
    };
    let details = (0..8).find_map(|_| find(&frame(Vec::new()), "Details")).expect("details of a map failure");
    frame(vec![click(details)]);
    let copy = (0..8).find_map(|_| find(&frame(Vec::new()), app_shell::chrome::COPY_DETAILS)).expect("the open details can be copied");
    let copied = frame(vec![click(copy)]);
    assert!(copied.platform.commands.iter().any(|command| matches!(command, egui::OutputCommand::CopyText(text) if text == why)), "the pop-out sends its failure details to the clipboard");
}

fn the_map_page_failure_opens_its_details_in_place_and_copies_them() {
    app_shell::install();
    let mut chrome = offscreen_chrome();
    let (mut app, token, _) = ready_map_app();
    let why = "Map unavailable.\nNo content was found.";
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Stopped { token, why: why.to_owned() }));
    let mut frame = |events| run_chrome_with(&mut chrome, &app, None, events, false, None, None);
    for _ in 0..4 {
        frame(Vec::new());
    }
    let closed = frame(Vec::new());
    let opened = frame(vec![click_node_in(&closed, app_shell::components::DETAILS)]);
    assert!(!opened.acts.iter().any(|act| matches!(act, Act::ShowDetail(_))), "the page has room, so Details opens in place, not in a popup: {:?}", opened.acts);
    let shown = frame(Vec::new());
    assert!(button_in(&shown, "Hide Details").is_some(), "the open details can be hidden again");
    let copied = frame(vec![click_node_in(&shown, app_shell::chrome::COPY_DETAILS)]);
    assert!(copied.platform.commands.iter().any(|command| matches!(command, egui::OutputCommand::CopyText(text) if text == why)), "Copy Details sends the whole failure to the clipboard");
}

fn the_map_not_following_note_sits_above_the_map_so_its_details_take_a_click() {
    app_shell::install();
    let mut chrome = offscreen_chrome();
    let (app, _, _) = ready_map_app();
    let refused = "Playback position refused.\nThe viewer asked for an hour past the end of the recording.";
    for _ in 0..4 {
        run_chrome_with(&mut chrome, &app, None, Vec::new(), false, None, Some(refused));
    }
    let details = chrome.tree().into_iter().find(|node| node.role == "Button" && node.label.as_deref() == Some(app_shell::components::DETAILS)).expect("the note offers its details");
    let at = details.bounds.expect("the Details button is drawn").center();
    let layer = chrome.context().layer_id_at(at).expect("a layer under the Details button");
    assert_ne!(layer.order, egui::Order::Background, "the note is drawn above the map, so the shell routes a click on it to the chrome and not to the map");
    let click = click_node(&chrome, app_shell::components::DETAILS);
    run_chrome_with(&mut chrome, &app, None, vec![click], false, None, Some(refused));
    run_chrome_with(&mut chrome, &app, None, Vec::new(), false, None, Some(refused));
    assert!(button_id(&chrome, "Hide Details").is_some(), "the note's details open in place");
}

fn button_in(out: &app_shell::chrome::Out, label: &str) -> Option<NodeId> {
    out.platform.accesskit_update.as_ref().and_then(|update| update.nodes.iter().find(|(_, node)| node.role() == egui::accesskit::Role::Button && node.label().as_deref() == Some(label)).map(|(id, _)| *id))
}

fn click_node_in(out: &app_shell::chrome::Out, label: &str) -> egui::Event {
    let target_node = button_in(out, label).unwrap_or_else(|| panic!("missing button {label}"));
    egui::Event::AccessKitActionRequest(ActionRequest { action: Action::Click, target_tree: TreeId::ROOT, target_node, data: None })
}

#[test]
fn camera_mode_focus_recapture_full_screen_and_pop_out_controls() {
    focus_and_lost_key_up_release_held_keys_and_route_raw_mouse_look_to_focused_map();
    toolbar_and_f12_order_and_viewer_escape_stay_synchronised_with_generation_guard();
    camera_mode_and_overlays_work_while_paused_and_while_playing_without_disrupting_the_clock();
    recapture_succeeds_after_escape_after_popover_refusal_and_after_window_focus_loss();
    stale_effects_after_a_page_switch_never_grab_or_clobber_the_map();
    opening_a_dialog_while_flying_releases_grab_and_closing_allows_recapture();
    the_map_page_pop_out_controls_open_move_retry_restart_and_bring_back_the_one_map_and_the_page_reads_as_a_plate();
    full_screen_enters_from_its_button_and_f11_and_the_overlay_shows_at_the_top_edge_with_exit();
    the_pop_out_handles_header_input_full_screen_and_failure_actions();
    the_map_page_failure_opens_its_details_in_place_and_copies_them();
    the_map_not_following_note_sits_above_the_map_so_its_details_take_a_click();
}

#[test]
fn map_settings_popover_playback_strip_loading_and_chrome_cache() {
    a_playback_button_keeps_its_hint_when_the_playhead_moves_without_input();
    the_map_settings_popover_holds_the_seven_switches_and_all_map_settings_and_writes_the_one_global_setting();
    keys_move_and_toggle_in_the_map_settings_popover_and_esc_hands_focus_back_to_the_gear();
    a_map_setting_that_fails_to_save_names_itself_on_the_settings_page_and_try_again_writes_it_again();
    the_playback_strip_mutes_and_unmutes_the_map();
    a_frame_where_only_the_playhead_moved_redraws_the_date_and_the_cursor_alone_whatever_the_library_and_the_pages_hold();
    the_sidebar_and_top_bar_draw_again_as_soon_as_art_arrives_and_not_otherwise();
    a_loading_map_shows_its_loading_state_centred_in_the_map_area_with_the_parts_on_hover_and_nothing_in_the_top_bar();
    a_loading_pop_out_shows_its_loading_state_centred_in_its_map_area_and_nothing_in_its_bar();
}

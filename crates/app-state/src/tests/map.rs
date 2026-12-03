use std::path::PathBuf;

use crate::check::{token, Explore};
use crate::map::{resolve, AircraftState, AircraftStatus, Camera, CameraMode, Map, MapEffect, MapEvent, MapModeChoice, MapSetting, MapToggles, MapView, ObservedCountry, Showing, ViewerChange, ViewerOptions};
use crate::machine::{Ignored, Machine, Outcome};
use crate::session::RecordingId;
use crate::settings::Settings;

fn showing(recording: u32, branch: u64) -> Showing {
    Showing { recording: RecordingId(format!("r{recording}")), path: PathBuf::from(format!("r{recording}.battleplan")), branch, revision: format!("revision {recording}"), joins: Default::default() }
}

#[test]
fn a_map_view_is_asked_for_ready_failed_or_closed_follows_its_recording_and_never_sticks() {
    Explore::<Map> {
        seed: 0x3a9f_0001,
        cases: 1024,
        start: || {
            let mut map = Map::default();
            map.step(MapEvent::Shows(Some(showing(0, 0))));
            map
        },
        decode: |map, choice, pick| {
            let t = token(&map.awaiting(), pick);
            match choice % 12 {
                0 => MapEvent::Open,
                1 => MapEvent::Close,
                2 => MapEvent::Retry,
                3 => MapEvent::Camera(Camera { mode: [CameraMode::Map, CameraMode::Fly, CameraMode::Walk][pick as usize % 3], overlays: pick % 2 == 0, aircraft: None }),
                4 => MapEvent::NextMonitor,
                5 | 6 => MapEvent::Created { token: t },
                7 => MapEvent::NotCreated { token: t, why: "The graphics device was lost.".into() },
                8 => MapEvent::Stopped { token: t, why: "The map stopped.".into() },
                9 => MapEvent::Changed {
                    token: t,
                    generation: map.generation().saturating_sub(u64::from(pick % 2)),
                    change: match pick % 5 {
                        0 => ViewerChange::Options(ViewerOptions { fog: pick % 8 == 0, ..ViewerOptions::default() }),
                        1 => ViewerChange::Toggle(MapSetting::Fog),
                        2 => ViewerChange::Aircraft(AircraftStatus { aircraft: Some("fighter".into()), state: [AircraftState::Loading, AircraftState::Ready][pick as usize / 4 % 2].clone() }),
                        3 => ViewerChange::Camera { mode: [CameraMode::Map, CameraMode::Fly, CameraMode::Walk][pick as usize / 5 % 3], overlays: pick % 2 == 0 },
                        _ => ViewerChange::Observe(ObservedCountry { slot: 1, tag: "ZZA".into(), sequence: u64::from(pick % 3) }),
                    },
                },
                _ => MapEvent::Shows(Some(showing(pick % 2, u64::from(pick / 2 % 2))).filter(|_| pick % 5 != 0)),
            }
        },
        users: |_| vec![MapEvent::Close, MapEvent::Retry],
        holds: |map| {
            assert_eq!(map.awaiting().is_empty(), matches!(map.state(), MapView::Closed { .. } | MapView::Failed { .. }));
            assert!(map.closed() || map.showing().is_some(), "an open surface names what it shows: {map:?}");
        },
    }
    .run();
}

#[test]
fn another_recording_destroys_the_surface_and_creates_one_for_it_while_another_branch_is_followed_in_place() {
    let mut map = Map::default();
    assert_eq!(map.step(MapEvent::Open), Outcome::Ignored(Ignored::NotNow), "a surface with nothing to show is not made");
    map.step(MapEvent::Shows(Some(showing(0, 0))));
    let [MapEffect::Create { token: first, showing: ref made, .. }] = map.step(MapEvent::Open).effects()[..] else { panic!() };
    assert_eq!(*made, showing(0, 0));
    map.step(MapEvent::Created { token: first });
    assert_eq!(map.step(MapEvent::Shows(Some(showing(0, 1)))), Outcome::none(), "the map follows a sample of another branch of its recording without a new map");
    assert!(matches!(map.state(), MapView::Ready { showing: held, .. } if *held == showing(0, 1)));
    let effects = map.step(MapEvent::Shows(Some(showing(1, 0)))).effects();
    let [MapEffect::Destroy { token: gone }, MapEffect::Create { token: second, showing: ref made, .. }] = effects[..] else { panic!("{effects:?}") };
    assert_eq!((gone, made), (first, &showing(1, 0)));
    assert_eq!(map.step(MapEvent::Stopped { token: first, why: "late".into() }), Outcome::Ignored(Ignored::Stale), "the old surface's late reply is stale");
    assert!(map.step(MapEvent::Created { token: second }).applied());
    assert_eq!(map.step(MapEvent::Shows(None)).effects(), [MapEffect::Destroy { token: second }]);
    assert!(matches!(map.state(), MapView::Closed { showing: None, .. }));
}

#[test]
fn a_surface_that_could_not_be_made_fails_by_name_keeps_its_camera_and_retries() {
    let mut map = Map::default();
    map.step(MapEvent::Shows(Some(showing(0, 0))));
    let fly = Camera { mode: CameraMode::Fly, overlays: true, aircraft: Some("bomber".into()) };
    map.step(MapEvent::Camera(fly.clone()));
    let [MapEffect::Create { token, ref camera, .. }] = map.step(MapEvent::Open).effects()[..] else { panic!() };
    assert_eq!(*camera, fly);
    map.step(MapEvent::NotCreated { token, why: "No adapter.".into() });
    assert!(matches!(map.state(), MapView::Failed { why, .. } if why == "No adapter."));
    assert_eq!(map.step(MapEvent::Created { token }), Outcome::Ignored(Ignored::Stale));
    let [MapEffect::Create { token, .. }] = map.step(MapEvent::Retry).effects()[..] else { panic!() };
    assert!(matches!(map.step(MapEvent::Created { token }).effects()[..], [MapEffect::Configure { .. }]));
    map.step(MapEvent::Stopped { token, why: "The pop-out map stopped.".into() });
    assert_eq!(map.kind(), "failed");
}

#[test]
fn map_toggles_resolve_widget_over_campaign_over_global() {
    let global = Settings::default().map;
    let campaign = MapToggles { fog: Some(false), ..MapToggles::default() };
    let widget = MapToggles { fog: Some(true), ..MapToggles::default() };
    assert!(resolve(&global, Some(&campaign), Some(&widget)).fog);
    assert!(!resolve(&global, Some(&campaign), None).fog);
    assert_eq!(resolve(&global, None, None).fog, global.fog);
}

#[test]
fn a_viewer_change_reaches_the_map_once_and_one_made_before_the_newest_instruction_is_stale() {
    let mut map = Map::default();
    map.step(MapEvent::Shows(Some(showing(0, 0))));
    let [MapEffect::Create { token, generation: made, .. }] = map.step(MapEvent::Open).effects()[..] else { panic!() };
    let [MapEffect::Configure { generation: configured, .. }] = map.step(MapEvent::Created { token }).effects()[..] else { panic!() };
    assert_eq!((made, configured), (map.generation(), map.generation()), "the instructions carry the generation the viewer will answer with");
    let changed = |generation, change| MapEvent::Changed { token, generation, change };

    let options = ViewerOptions { map_mode: Some("supply".into()), ..ViewerOptions::default() };
    assert_eq!(map.step(changed(configured, ViewerChange::Options(options.clone()))), Outcome::none(), "a viewer change is kept and sends nothing back to the viewer");
    assert_eq!(map.feedback().options.as_ref(), Some(&options));
    assert_eq!(map.step(changed(configured, ViewerChange::Options(options.clone()))), Outcome::Ignored(Ignored::Unchanged), "the same report twice is taken once");

    let modes = vec![MapModeChoice { token: "default".into(), label: "Default".into(), unavailable: None }];
    assert_eq!(map.step(changed(configured, ViewerChange::Modes(modes.clone()))), Outcome::none());
    let aircraft = AircraftStatus { aircraft: Some("fighter".into()), state: AircraftState::Ready };
    assert_eq!(map.step(changed(configured, ViewerChange::Aircraft(aircraft.clone()))), Outcome::none());
    assert_eq!(map.step(changed(configured, ViewerChange::Toggle(MapSetting::Fog))), Outcome::none());
    assert_eq!((map.feedback().modes.clone(), map.feedback().aircraft.clone(), map.feedback().toggles, map.feedback().last_toggle), (modes, Some(aircraft), 1, Some(MapSetting::Fog)));

    let observed = |slot, sequence| ViewerChange::Observe(ObservedCountry { slot, tag: "ZZA".into(), sequence });
    assert_eq!(map.step(changed(configured, observed(3, 5))), Outcome::none());
    assert_eq!(map.step(changed(configured, observed(2, 4))), Outcome::Ignored(Ignored::Stale), "an older observation is stale");

    let fly = Camera { mode: CameraMode::Fly, overlays: true, aircraft: Some("fighter".into()) };
    let [MapEffect::Configure { generation: newer, .. }] = map.step(MapEvent::Camera(fly)).effects()[..] else { panic!() };
    assert!(newer > configured);
    assert_eq!(
        map.step(changed(configured, ViewerChange::Options(ViewerOptions::default()))),
        Outcome::Ignored(Ignored::Stale),
        "a report the viewer made before it was given the newest instruction is a stale echo"
    );
    assert_eq!(map.feedback().options.as_ref(), Some(&options));
    assert_eq!(map.step(changed(newer, ViewerChange::Options(ViewerOptions::default()))), Outcome::none());

    let [MapEffect::Destroy { .. }, MapEffect::Create { token: again, .. }] = map.step(MapEvent::Retry).effects()[..] else { panic!() };
    assert_eq!(map.feedback(), &Default::default(), "a new viewer starts with nothing reported");
    assert_eq!(map.step(changed(newer, ViewerChange::Toggle(MapSetting::Fog))), Outcome::Ignored(Ignored::Stale), "the old viewer's report is stale by its token");
    assert_ne!(again, token);
}

#[test]
fn viewer_camera_mode_changes_sync_with_toolbar_commands_without_echoing_or_dropping_aircraft() {
    let mut map = Map::default();
    map.step(MapEvent::Shows(Some(showing(0, 0))));
    let saved = Camera::default().with_aircraft(Some("spitfire".into()));
    map.step(MapEvent::Camera(saved));
    let [MapEffect::Create { token, .. }] = map.step(MapEvent::Open).effects()[..] else { panic!() };
    let [MapEffect::Configure { generation: g1, .. }] = map.step(MapEvent::Created { token }).effects()[..] else { panic!() };
    assert_eq!(map.camera().active_aircraft(), None);

    let report = |generation, mode, overlays| MapEvent::Changed { token, generation, change: ViewerChange::Camera { mode, overlays } };
    assert_eq!(map.step(report(g1, CameraMode::Fly, false)), Outcome::none(), "F12 into Fly updates the reducer with no Configure echo");
    assert_eq!(map.camera(), &Camera { mode: CameraMode::Fly, overlays: false, aircraft: Some("spitfire".into()) });
    assert_eq!(map.camera().active_aircraft(), Some("spitfire"));
    assert_eq!(map.step(report(g1, CameraMode::Fly, false)), Outcome::Ignored(Ignored::Unchanged), "a duplicate report is ignored");

    let [MapEffect::Configure { generation: g2, ref camera, .. }] = map.step(MapEvent::Camera(map.camera().with_overlays(true))).effects()[..] else { panic!() };
    assert!(g2 > g1);
    assert_eq!(camera, &Camera { mode: CameraMode::Fly, overlays: true, aircraft: Some("spitfire".into()) });
    assert_eq!(map.step(report(g1, CameraMode::Map, false)), Outcome::Ignored(Ignored::Stale), "a report from before the toolbar command is stale");
    assert_eq!(map.camera().mode, CameraMode::Fly);

    assert_eq!(map.step(report(g2, CameraMode::Walk, true)), Outcome::none(), "a later F12 into Walk at the current generation applies");
    assert_eq!(map.camera(), &Camera { mode: CameraMode::Walk, overlays: true, aircraft: Some("spitfire".into()) });
    assert_eq!(map.camera().active_aircraft(), None);

    assert_eq!(map.step(report(g2, CameraMode::Map, true)), Outcome::none(), "Escape back to Map preserves overlays preference and saved aircraft");
    assert_eq!(map.camera(), &Camera { mode: CameraMode::Map, overlays: true, aircraft: Some("spitfire".into()) });
}

#[test]
fn changing_active_aircraft_clears_stale_status_while_overlays_keeps_it() {
    let mut map = Map::default();
    map.step(MapEvent::Shows(Some(showing(0, 0))));
    let [MapEffect::Create { token, .. }] = map.step(MapEvent::Open).effects()[..] else { panic!() };
    map.step(MapEvent::Created { token });

    let [MapEffect::Configure { generation: g1, .. }] = map.step(MapEvent::Camera(Camera { mode: CameraMode::Fly, overlays: false, aircraft: Some("zz_kestrel".into()) })).effects()[..] else { panic!() };
    let loading = AircraftStatus { aircraft: Some("zz_kestrel".into()), state: AircraftState::Loading };
    let refused = AircraftStatus { aircraft: Some("zz_kestrel".into()), state: AircraftState::Refused("missing mesh".into()) };
    assert_eq!(map.step(MapEvent::Changed { token, generation: g1, change: ViewerChange::Aircraft(loading.clone()) }), Outcome::none());
    assert_eq!(map.feedback().aircraft.as_ref(), Some(&loading));
    assert_eq!(map.step(MapEvent::Changed { token, generation: g1, change: ViewerChange::Aircraft(refused.clone()) }), Outcome::none());
    assert_eq!(map.feedback().aircraft.as_ref(), Some(&refused));

    let [MapEffect::Configure { generation: g2, .. }] = map.step(MapEvent::Camera(map.camera().with_overlays(true))).effects()[..] else { panic!() };
    assert_eq!(map.feedback().aircraft.as_ref(), Some(&refused), "toggling overlays keeps current aircraft status");

    let [MapEffect::Configure { generation: g3, .. }] = map.step(MapEvent::Camera(map.camera().with_aircraft(Some("zz_falcon".into())))).effects()[..] else { panic!() };
    assert!(g3 > g2);
    assert_eq!(map.feedback().aircraft, None, "switching aircraft clears previous refusal until the viewer reports at the new generation");
    assert_eq!(
        map.step(MapEvent::Changed { token, generation: g2, change: ViewerChange::Aircraft(refused) }),
        Outcome::Ignored(Ignored::Stale),
        "late aircraft status from the superseded selection is rejected as stale"
    );

    let ready = AircraftStatus { aircraft: Some("zz_falcon".into()), state: AircraftState::Ready };
    assert_eq!(map.step(MapEvent::Changed { token, generation: g3, change: ViewerChange::Aircraft(ready.clone()) }), Outcome::none());
    assert_eq!(map.feedback().aircraft.as_ref(), Some(&ready));

    let [MapEffect::Configure { generation: g4, .. }] = map.step(MapEvent::Camera(map.camera().with_aircraft(None))).effects()[..] else { panic!() };
    assert!(g4 > g3);
    assert_eq!(map.feedback().aircraft, None, "ejecting to free camera clears the old aircraft status");
}
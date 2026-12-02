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
                    change: match pick % 4 {
                        0 => ViewerChange::Options(ViewerOptions { fog: pick % 8 == 0, ..ViewerOptions::default() }),
                        1 => ViewerChange::Toggle(MapSetting::Fog),
                        2 => ViewerChange::Camera { mode: [CameraMode::Map, CameraMode::Fly, CameraMode::Walk][pick as usize % 3], overlays: pick % 2 == 0 },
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
    let campaign = MapToggles { fog: Some(false), day_night: Some(false), allied_plans: None };
    let widget = MapToggles { fog: Some(true), ..MapToggles::default() };
    let shown = resolve(&global, Some(&campaign), Some(&widget));
    assert_eq!((shown.fog, shown.day_night, shown.allied_plans), (true, false, global.allied_plans));
}

#[test]
fn viewer_changes_reach_map_reducer_once_with_generation_and_suppress_stale_echoes() {
    let mut map = Map::default();
    map.step(MapEvent::Shows(Some(showing(0, 0))));
    let [MapEffect::Create { token, .. }] = map.step(MapEvent::Open).effects()[..] else { panic!() };
    let created_gen = map.generation();
    assert!(map.step(MapEvent::Created { token }).applied());

    let opts = ViewerOptions { fog: false, map_mode: Some("supply".into()), ..ViewerOptions::default() };
    assert_eq!(
        map.step(MapEvent::Changed { token, generation: created_gen, change: ViewerChange::Options(opts.clone()) }),
        Outcome::none(),
        "first viewer change is accepted without echoing Configure back to the viewer"
    );
    assert_eq!(map.feedback().options.as_ref(), Some(&opts));
    assert_eq!(
        map.step(MapEvent::Changed { token, generation: created_gen, change: ViewerChange::Options(opts) }),
        Outcome::Ignored(Ignored::Unchanged),
        "duplicate echo at the same generation is suppressed"
    );

    let modes = vec![MapModeChoice { token: "default".into(), label: "Default".into(), unavailable: None }];
    assert_eq!(
        map.step(MapEvent::Changed { token, generation: created_gen, change: ViewerChange::Modes(modes.clone()) }),
        Outcome::none()
    );
    assert_eq!(map.feedback().modes, modes);

    let aircraft = AircraftStatus { aircraft: Some("fighter".into()), state: AircraftState::Ready };
    assert_eq!(
        map.step(MapEvent::Changed { token, generation: created_gen, change: ViewerChange::Aircraft(aircraft.clone()) }),
        Outcome::none()
    );
    assert_eq!(map.feedback().aircraft.as_ref(), Some(&aircraft));

    assert_eq!(
        map.step(MapEvent::Changed { token, generation: created_gen, change: ViewerChange::Observe(ObservedCountry { slot: 3, tag: "ZZA".into(), sequence: 5 }) }),
        Outcome::none()
    );
    assert_eq!(
        map.step(MapEvent::Changed { token, generation: created_gen, change: ViewerChange::Observe(ObservedCountry { slot: 2, tag: "ZZB".into(), sequence: 4 }) }),
        Outcome::Ignored(Ignored::Stale),
        "older observe sequence is rejected"
    );

    let fly = Camera { mode: CameraMode::Fly, overlays: true, aircraft: Some("fighter".into()) };
    assert!(matches!(map.step(MapEvent::Camera(fly)).effects()[..], [MapEffect::Configure { .. }]));
    let next_gen = map.generation();
    assert!(next_gen > created_gen);

    assert_eq!(
        map.step(MapEvent::Changed { token, generation: created_gen, change: ViewerChange::Camera { mode: CameraMode::Map, overlays: false } }),
        Outcome::Ignored(Ignored::Stale),
        "stale generation echo cannot overwrite the host's newer camera state"
    );
    assert_eq!(map.camera().mode, CameraMode::Fly);

    assert_eq!(
        map.step(MapEvent::Changed { token, generation: next_gen, change: ViewerChange::Camera { mode: CameraMode::Walk, overlays: false } }),
        Outcome::none(),
        "current-generation viewer mode change applies once with no Configure echo"
    );
    assert_eq!((map.camera().mode, map.camera().overlays), (CameraMode::Walk, false));
}

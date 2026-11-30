use crate::check::{token, Explore};
use crate::map::{resolve, Camera, CameraMode, Map, MapEffect, MapEvent, MapToggles, MapView};
use crate::machine::{Ignored, Machine, Outcome};
use crate::settings::Settings;

#[test]
fn a_map_view_is_asked_for_ready_failed_or_closed_and_never_sticks() {
    Explore::<Map> {
        seed: 0x3a9f_0001,
        cases: 768,
        start: Map::default,
        decode: |map, choice, pick| {
            let t = token(&map.awaiting(), pick);
            match choice % 9 {
                0 => MapEvent::Open,
                1 => MapEvent::Close,
                2 => MapEvent::Retry,
                3 => MapEvent::Camera(Camera { mode: [CameraMode::Map, CameraMode::Fly, CameraMode::Walk][pick as usize % 3], overlays: pick % 2 == 0, aircraft: None }),
                4 => MapEvent::NextMonitor,
                5 | 6 => MapEvent::Created { token: t },
                7 => MapEvent::NotCreated { token: t, why: "The graphics device was lost.".into() },
                _ => MapEvent::Stopped { token: t, why: "The map stopped.".into() },
            }
        },
        users: |_| vec![MapEvent::Close, MapEvent::Retry],
        holds: |map| assert_eq!(map.awaiting().is_empty(), matches!(map.state(), MapView::Closed { .. } | MapView::Failed { .. })),
    }
    .run();
}

#[test]
fn a_surface_that_could_not_be_made_fails_by_name_keeps_its_camera_and_retries() {
    let mut map = Map::default();
    let fly = Camera { mode: CameraMode::Fly, overlays: true, aircraft: Some("bomber".into()) };
    map.step(MapEvent::Camera(fly.clone()));
    let [MapEffect::Create { token, ref camera }] = map.step(MapEvent::Open).effects()[..] else { panic!() };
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

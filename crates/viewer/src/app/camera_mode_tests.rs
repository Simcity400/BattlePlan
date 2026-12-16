
use super::{Config, Options, Viewer, drop};
use crate::controls::{Frame, flight::Flight, walker::World};
use dashboard_core::protocol::CameraMode;
use eframe::egui;
use std::sync::{Arc, Mutex};
use viewer_gpu::camera::{Camera, MapDefines, MapSize, Pose};

const MAP: MapSize = MapSize {
    width: 5632,
    height: 2048,
};
const AT: [f32; 2] = [1234.0, 567.0];

fn viewer() -> Viewer {
    Viewer::create(
        Config::default(),
        Options::default(),
        None,
        Arc::new(Mutex::new(None)),
        None,
    )
}

fn map_camera() -> Camera {
    Camera {
        center: [3000.0, 1000.0],
        height: 500.0,
        map: MAP,
        defines: MapDefines::test(),
        pose: Pose::Free(viewer_gpu::camera::Free::new(
            0.0,
            -0.2,
            viewer_gpu::camera::Lens::MAP,
        )),
    }
}

#[test]
fn camera_interpolation_advances_on_the_host_frame_clock_while_paused() {
    let ground_view = map_camera();
    let overview = Camera {
        center: [2000.0, 1000.0],
        height: 3000.0,
        pose: Pose::Map,
        ..ground_view
    };
    let mut transition = Some((ground_view, None));
    let mut drawn = ground_view;
    for index in 0..72 {
        (drawn, transition) = super::step_mode_transition(
            transition,
            overview,
            [1440, 900],
            120.0 + f64::from(index) * 0.016,
            index == 0,
            false,
        );
        if index == 0 {
            assert_eq!(drawn, ground_view);
        }
        if index == 1 {
            assert_ne!(drawn, ground_view, "the first frame after placement starts the move");
        }
        if index == 30 {
            assert_ne!(drawn, ground_view);
            assert_ne!(drawn, overview);
        }
    }
    assert!(transition.is_none());
    assert_eq!(drawn, overview);
}

#[test]
fn a_long_frame_does_not_skip_the_camera_transition() {
    let from = map_camera();
    let to = Camera { height: 3000.0, pose: Pose::Map, ..from };
    let pixels = [1440, 900];
    let (_, start) = super::step_mode_transition(Some((from, None)), to, pixels, 20.0, false, false);
    let (late, pending) = super::step_mode_transition(start, to, pixels, 22.0, false, false);
    let (ordinary, _) = super::step_mode_transition(start, to, pixels, 20.0 + 1.0 / 30.0, false, false);
    assert!(pending.is_some());
    assert_eq!(late, ordinary);
    assert_ne!(late, to);
}

#[test]
fn choosing_a_map_point_starts_the_flight_above_that_terrain_not_the_overview() {
    use crate::controls::flight::Airframe;

    let overview = Camera {
        height: 3000.0,
        pose: Pose::Map,
        ..map_camera()
    };
    let ground = 24.0;
    let floor = |_, _| ground;
    let flight = super::fly::flight_from_selection(&overview, Some(AT), floor, &Airframe::NONE);
    assert_eq!([flight.position[0], flight.position[2]], AT);
    assert!((36.0..=96.0).contains(&(flight.position[1] - ground)));
    assert_eq!(flight.pitch, 0.0);
}

fn run(viewer: &mut Viewer, mode: CameraMode, ctx: &egui::Context) {
    viewer.set_camera_mode(mode, false, ctx);
    viewer.start_pick = drop::Pick::At(AT);
    match mode {
        CameraMode::Walk => {
            let ground = |_: f32, _: f32| 12.0;
            let world = World {
                ground: &ground,
                map: [MAP.x(), MAP.y()],
                ceiling: 3000.0,
            };
            viewer
                .walk
                .camera(&Frame::default(), 0.0, map_camera(), AT, &world);
        }
        CameraMode::Fly => {
            viewer.flight = Some(Flight::new([AT[0], 300.0, AT[1]], 0.0, 0.0, 0.0));
        }
        CameraMode::Map => {}
    }
}

#[test]
fn every_camera_mode_choice_is_taken_from_every_other() {
    let ctx = egui::Context::default();
    let modes = [CameraMode::Map, CameraMode::Fly, CameraMode::Walk];
    for from in modes {
        for to in modes {
            if from == to {
                continue;
            }
            let mut viewer = viewer();
            if from != CameraMode::Map {
                run(&mut viewer, from, &ctx);
                assert_eq!(viewer.free_mode_ground(), Some(AT), "{from:?} runs");
            }
            viewer.set_camera_mode(to, false, &ctx);
            assert_eq!(viewer.camera_mode, to, "{from:?} -> {to:?}");
            match (from, to) {
                (_, CameraMode::Map) => {
                    assert_eq!(viewer.start_pick, drop::Pick::Idle, "{from:?} -> {to:?}");
                    assert!(viewer.mode_transition.is_none(), "{from:?} returns directly to Map");
                }
                (CameraMode::Map, _) => {
                    assert!(viewer.start_pick.choosing(), "{from:?} -> {to:?}");
                }
                _ => assert_eq!(
                    viewer.start_pick.at(),
                    Some(AT),
                    "{from:?} -> {to:?} starts where {from:?} stood"
                ),
            }
            assert!(viewer.flight.is_none(), "{from:?} -> {to:?} keeps no flight");
            assert!(
                viewer.free_cam.is_none(),
                "{from:?} -> {to:?} keeps no free camera"
            );
            assert_eq!(
                viewer.walk.standing(),
                None,
                "{from:?} -> {to:?} keeps no walker"
            );
            if from == CameraMode::Walk && to == CameraMode::Fly {
                assert!(
                    viewer.mode_handover.is_some(),
                    "Walk -> Fly preserves eye pose for handover"
                );
            }
        }
    }
}

#[test]
fn third_person_walk_hands_over_rendered_orbit_eye_and_reports_unloaded_figure() {
    let ctx = egui::Context::default();
    let mut viewer = viewer();
    viewer.set_camera_mode(CameraMode::Walk, false, &ctx);
    viewer.start_pick = drop::Pick::At(AT);
    let ground = |_: f32, _: f32| 12.0;
    let world = World {
        ground: &ground,
        map: [MAP.x(), MAP.y()],
        ceiling: 3000.0,
    };
    let toggle = Frame {
        pressed: vec![egui::Key::V],
        ..Frame::default()
    };
    let rendered = viewer
        .walk
        .camera(&toggle, 0.0, map_camera(), AT, &world);
    assert!(viewer.walk.figure_missing());
    viewer.set_camera_mode(CameraMode::Fly, false, &ctx);
    let (eye, yaw, pitch) = viewer.mode_handover.expect("rendered eye handed over");
    assert!((eye[0] - rendered.eye()[0]).abs() < 1e-4);
    assert!((eye[1] - rendered.eye()[1]).abs() < 1e-4);
    assert!((eye[2] - rendered.eye()[2]).abs() < 1e-4);
    let free = rendered.free().unwrap();
    assert!((yaw - free.yaw).abs() < 1e-4 && (pitch - free.pitch).abs() < 1e-4);
}

#[test]
fn releasing_viewer_input_clears_pointer_grab_and_held_keys_so_next_capture_grabs_again() {
    let ctx = egui::Context::default();
    let mut viewer = viewer();
    viewer.set_camera_mode(CameraMode::Fly, true, &ctx);
    assert_eq!(viewer.camera_mode(), (CameraMode::Fly, true));

    let press_w = egui::Event::Key {
        key: egui::Key::W,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let now = viewer.started;
    let held = viewer.input.frame(crate::controls::Window {
        events: &[press_w],
        focused: true,
        modifiers: egui::Modifiers::NONE,
        now,
    });
    assert!(held.held(egui::Key::W));

    viewer.input.capture();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| viewer.grab_pointer(ui.ctx()));
    output.textures_delta.clear();
    assert!(viewer.pointer_grabbed());
    let grabbed = output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .is_some_and(|root| root.commands.iter().any(|cmd| matches!(cmd, egui::ViewportCommand::CursorGrab(egui::CursorGrab::Confined))));
    assert!(grabbed, "initial capture sends CursorGrab::Confined");

    viewer.release_input(&ctx);
    assert!(!viewer.input.captured());
    assert!(!viewer.input.active());
    assert!(!viewer.pointer_grabbed());

    viewer.input.capture();
    let mut again = ctx.run_ui(egui::RawInput::default(), |ui| viewer.grab_pointer(ui.ctx()));
    again.textures_delta.clear();
    assert!(viewer.pointer_grabbed());
    let regrabbed = again
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .is_some_and(|root| root.commands.iter().any(|cmd| matches!(cmd, egui::ViewportCommand::CursorGrab(egui::CursorGrab::Confined))));
    assert!(regrabbed, "after host release, recapturing sends CursorGrab::Confined again");
}

#[test]
fn a_camera_transition_starts_at_the_previous_view_and_finishes_at_the_exact_target() {
    let from = Camera { pose: Pose::Map, ..map_camera() };
    let to = Camera {
        center: [3009.0, 997.0],
        height: 35.0,
        ..map_camera()
    };
    let pixels = [1200, 760];
    assert_eq!(super::camera_between(from, to, pixels, 0.0), from);
    assert_eq!(super::camera_between(from, to, pixels, 1.0), to);
    let early = super::camera_between(from, to, pixels, 0.25);
    let middle = super::camera_between(from, to, pixels, 0.5);
    let late = super::camera_between(from, to, pixels, 0.75);
    assert!(from.height > early.height && early.height > middle.height);
    assert!(middle.height > late.height && late.height > to.height);
    assert_eq!(super::camera_between(middle, from, pixels, 0.0), middle);
    let west = Camera { center: [MAP.x() - 1.0, 800.0], ..to };
    let east = Camera { center: [1.0, 800.0], ..to };
    let across = super::camera_between(west, east, pixels, 0.5).center[0];
    assert!((across - MAP.x()).abs() < 1.0, "must take the short path over the seam");

    let ctx = egui::Context::default();
    let mut viewer = viewer();
    viewer.camera_mode = CameraMode::Walk;
    viewer.start_pick = drop::Pick::At(AT);
    viewer.last_mode_camera = Some(middle);
    viewer.set_camera_mode(CameraMode::Fly, false, &ctx);
    assert_eq!(viewer.mode_transition, Some((middle, None)));
    assert_eq!(viewer.start_pick.at(), Some(AT));
    viewer.choose_aircraft(Some("aircraft_fixture".into()));
    assert!(viewer.start_pick.choosing(), "a selected aircraft must place before flying");
    assert_eq!(viewer.mode_transition, Some((middle, None)));
    viewer.start_pick = drop::Pick::At(AT);
    viewer.choose_aircraft(Some("aircraft_fixture".into()));
    assert_eq!(viewer.start_pick.at(), Some(AT), "repeated host state cannot restart placement");
    viewer.set_camera_mode(CameraMode::Map, false, &ctx);
    assert!(viewer.mode_transition.is_none(), "return to Map is immediate");
}

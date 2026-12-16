
use super::Viewer;
use crate::controls::flight::{self, Airframe, Flight, View};
use crate::controls::walker::{FALLBACK_FIGURE, FLY_PACE, VIEW_PITCH_START, Walker, World, free_speed_limits};
use crate::controls::Frame;
use crate::document::Document;
use viewer_gpu::camera::{Camera, WATER_HEIGHT};
use viewer_gpu::province_map::HeightField;
use viewer_aircraft::aircraft::PlayerAircraft;
use viewer_models::ModelInstance;
use viewer_world::scene::PlayerModel;

pub(crate) const LABEL: &str = "flying aircraft";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Scripted {
    pub position: [f32; 3],
    pub attitude: [f32; 3],
    pub view: View,
    pub free: bool,
    pub steer: [f32; 3],
}

impl Scripted {
    pub(crate) fn frame(&self, dt: f32) -> Frame {
        Frame {
            dt,
            steer: self.steer,
            ..Frame::default()
        }
    }

    fn flight(&self) -> Flight {
        let [yaw, pitch, roll] = self.attitude;
        let mut flight = Flight::new(self.position, yaw, pitch, roll);
        flight.view = self.view;
        flight
    }
}

pub(super) fn placed(
    aircraft: Option<usize>,
    sight: Option<ModelInstance>,
) -> Option<(usize, ModelInstance)> {
    aircraft.zip(sight)
}

pub(super) fn default_free_speed(height: f32, ground: f32, ceiling: f32) -> f32 {
    let [smallest, largest] = free_speed_limits(ceiling);
    let above = (height - ground).max(4.0);
    (above * 0.25 / FLY_PACE).clamp(smallest, largest)
}

pub(super) fn flight_from_selection(
    map: &Camera,
    start: Option<[f32; 2]>,
    floor: impl Fn(f32, f32) -> f32,
    airframe: &Airframe,
) -> Flight {
    let Some([x, z]) = start else {
        return Flight::from_map(map, &floor, airframe.size);
    };
    let ground = floor(x, z).max(WATER_HEIGHT);
    let [east, _, north] = map.look_direction();
    let above_ground = (airframe.size * 12.0).clamp(36.0, 96.0);
    Flight::handover(
        [x, ground + above_ground, z],
        east.atan2(north),
        map,
        &floor,
        airframe,
    )
}

fn airframe(document: &Document, aircraft: Option<usize>, synchronous: bool) -> Airframe {
    let assets = if synchronous {
        document.aircraft.try_load().ok()
    } else {
        document.aircraft.try_get().and_then(|loaded| loaded.as_ref().ok())
    };
    let Some(assets) = assets else {
        return Airframe::NONE;
    };
    let ground = assets
        .ground_contact()
        .unwrap_or(Airframe::NONE.ground);
    let Some(slot) = aircraft else {
        return Airframe {
            ground,
            ..Airframe::NONE
        };
    };
    let library = assets.library();
    Airframe {
        size: library
            .meshes
            .get(slot)
            .map(|mesh| mesh.radius)
            .filter(|radius| radius.is_finite() && *radius > 0.0)
            .unwrap_or(flight::DEFAULT_SIZE),
        explodes: library.has_state(slot, flight::EXPLODE),
        ground,
    }
}

fn camera_size(shown: f32, target: f32, dt: f32) -> f32 {
    if (shown - target).abs() < 0.001 {
        return target;
    }
    shown + (target - shown) * (1.0 - (-9.0 * dt).exp())
}

impl Viewer {
    pub(crate) fn fly_aircraft(&self, document: &Document) -> Option<&PlayerAircraft> {
        let assets = document.aircraft.try_get()?.as_ref().ok()?;
        self.fly_aircraft.ready(assets)
    }

    pub(super) fn fly_refusals(&self, document: &Document) -> Vec<String> {
        let mut refusals = Vec::new();
        if let Some(reason) = self.fly_aircraft.refusal() {
            refusals.push(format!(
                "Fly flies the free camera instead of the chosen aircraft: {reason}"
            ));
        }
        if let Some(flight) = &self.flight
            && let flight::Phase::Wrecked { .. } = flight.phase
        {
            refusals.push(
                "The flying mode's aircraft cannot fly again: no point of the map has room for it \
                 under the content's CAMERA_MAX_HEIGHT"
                    .to_owned(),
            );
        }
        if self.camera_mode == super::CameraMode::Fly || document.aircraft.is_ready() {
            if let Some(Ok(assets)) = document.aircraft.try_get()
                && let Err(reason) = assets.ground_contact()
            {
                refusals.push(format!(
                    "The flying mode's aircraft meets the drawn ground itself and goes at once when it \
                     crashes: {reason}"
                ));
            }
        }
        refusals
    }

    pub(super) fn fly(
        &mut self,
        document: &Document,
        map: Camera,
        start: Option<[f32; 2]>,
        wheel: f32,
        controls: &Frame,
    ) -> Camera {
        let field = HeightField {
            width: document.map.width,
            height: document.map.height,
            values: document.assets.heightmap_texels(),
        };
        let floor = |x: f32, z: f32| field.surface_height(x, z);
        let scripted = self.options.fly;
        let ready = self.fly_aircraft(document).map(|aircraft| aircraft.slot);
        let synchronous = scripted.is_some() || self.saves_a_frame() || self.for_export();
        let pending = !synchronous && ready.is_none() && self.fly_aircraft.choice().is_some()
            && self.fly_aircraft.refusal().is_none() && !document.aircraft.try_get().is_some_and(Result::is_err);
        let pilot_aircraft = match scripted {
            Some(scripted) => !scripted.free,
            None => ready.is_some() || pending,
        };
        if !pilot_aircraft {
            self.flying = None;
            let world = World::of(&map, &floor);
            let free = self.free_cam.get_or_insert_with(|| {
                if let Some(scripted) = scripted {
                    let g = floor(scripted.position[0], scripted.position[2]).max(WATER_HEIGHT);
                    let base = default_free_speed(scripted.position[1], g, world.ceiling);
                    Walker::free_camera(
                        scripted.position,
                        scripted.attitude[0],
                        scripted.attitude[1],
                        base,
                        base,
                        &world,
                    )
                } else if let Some(flight) = self.flight.take() {
                    let (eye, yaw, pitch) = self
                        .last_fly_eye
                        .take()
                        .unwrap_or((flight.position, flight.yaw, 0.0));
                    let g = floor(eye[0], eye[2]).max(WATER_HEIGHT);
                    let base = default_free_speed(eye[1], g, world.ceiling);
                    let speed = self.free_cam_speed.unwrap_or(base);
                    Walker::free_camera(eye, yaw, pitch, base, speed, &world)
                } else if let Some((eye, yaw, pitch)) = self.mode_handover.take() {
                    let g = floor(eye[0], eye[2]).max(WATER_HEIGHT);
                    let base = default_free_speed(eye[1], g, world.ceiling);
                    let speed = self.free_cam_speed.unwrap_or(base);
                    Walker::free_camera(eye, yaw, pitch, base, speed, &world)
                } else {
                    let start_flight = flight_from_selection(&map, start, &floor, &Airframe::NONE);
                    let g = floor(start_flight.position[0], start_flight.position[2])
                        .max(WATER_HEIGHT);
                    let base = default_free_speed(start_flight.position[1], g, world.ceiling);
                    let speed = self.free_cam_speed.unwrap_or(base);
                    Walker::free_camera(
                        start_flight.position,
                        start_flight.yaw,
                        VIEW_PITCH_START,
                        base,
                        speed,
                        &world,
                    )
                }
            });
            free.update(controls, wheel, FALLBACK_FIGURE, &world);
            self.free_cam_speed = Some(free.scale);
            return free.camera(map, FALLBACK_FIGURE, &world);
        }
        let airframe = airframe(document, ready, synchronous);
        if synchronous || self.flight.is_none() {
            self.flight_camera_size = airframe.size;
        } else {
            self.flight_camera_size = camera_size(self.flight_camera_size, airframe.size, controls.dt);
        }
        let preferred_view = self.fly_view;
        let flight = self.flight.get_or_insert_with(|| match scripted {
            Some(scripted) => scripted.flight(),
            None => {
                let mut flight = if let Some(free) = self.free_cam.take() {
                    Flight::handover(free.feet, free.view_yaw, &map, &floor, &airframe)
                } else if let Some((eye, yaw, _)) = self.mode_handover.take() {
                    Flight::handover(eye, yaw, &map, &floor, &airframe)
                } else {
                    flight_from_selection(&map, start, &floor, &airframe)
                };
                flight.view = preferred_view;
                flight
            }
        });
        let played = ready.and_then(|slot| {
            self.scene
                .as_ref()?
                .player_play_position(flight.animation_key(slot))
        });
        flight.update(
            controls,
            &map,
            &floor,
            &airframe,
            played,
            &mut self.fly_footprints,
        );
        self.fly_view = flight.view;
        let sight = flight.sight(map, &floor, &Airframe { size: self.flight_camera_size, ..airframe });
        self.last_fly_eye = sight
            .camera
            .free()
            .map(|free| (sight.camera.eye(), free.yaw, free.pitch));
        self.flying = placed(ready, sight.aircraft);
        sight.camera
    }

    pub(super) fn fly_model<'a>(
        flying: Option<(usize, ModelInstance)>,
        library: &'a viewer_models::ModelLibrary,
    ) -> Option<PlayerModel<'a>> {
        flying.map(|(mesh, instance)| PlayerModel {
            library,
            label: LABEL,
            mesh,
            instance,
        })
    }

    pub(super) fn flight_line(&self, document: &Document) -> Option<String> {
        if let Some(free) = &self.free_cam {
            let [x, y, z] = free.feet;
            return Some(format!(
                "Flight: free camera at {x:.3},{y:.3},{z:.3}, heading {:.2}, pitch {:.2} degrees, \
                 speed x{:.2}",
                free.view_yaw.to_degrees(),
                free.view_pitch.to_degrees(),
                free.speed_multiplier(),
            ));
        }
        let flight = self.flight.as_ref()?;
        let [x, y, z] = flight.position;
        Some(format!(
            "Flight: {} at {x:.3},{y:.3},{z:.3}, heading {:.2}, pitch {:.2}, bank {:.2} degrees, \
             {:.2} units/s, {:?} view, {:?}, {} crashes",
            self.fly_aircraft(document)
                .map_or("no aircraft", |aircraft| aircraft.name.as_str()),
            flight.yaw.to_degrees(),
            flight.pitch.to_degrees(),
            flight.roll.to_degrees(),
            flight.speed,
            flight.view,
            flight.phase,
            flight.crashes,
        ))
    }
}

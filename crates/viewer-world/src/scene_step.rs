use super::{BUILDING_TILE, BuildingHistory, ModelPass, UnitGates, hidden_map_frame_actors};
use viewer_gpu::line_lod::wrap_offsets;
use viewer_gpu::line_lod::MARGIN;
use std::{collections::BTreeSet, sync::Arc};
use viewer_gpu::camera::Camera;

struct Part {
    name: &'static str,
    began: Option<(std::time::Instant, Option<std::time::Duration>)>,
}

impl Part {
    fn new(name: &'static str) -> Self {
        let began = viewer_runtime::view_record::on()
            .then(|| (std::time::Instant::now(), viewer_runtime::profiling::current_thread_cpu_time()));
        Self { name, began }
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        let Some((wall, cpu)) = self.began else {
            return;
        };
        use viewer_runtime::view_record::add;
        add("presentation_wall_us", self.name, wall.elapsed().as_micros() as u64);
        if let (Some(cpu), Some(now)) = (cpu, viewer_runtime::profiling::current_thread_cpu_time()) {
            add("presentation_cpu_us", self.name, now.saturating_sub(cpu).as_micros() as u64);
        }
    }
}

pub(super) struct Presentation<'a> {
    pub graphics: &'a dashboard_core::protocol::MapGraphics,
    pub trains: Option<&'a mut (
        ModelPass,
        Arc<viewer_rail::trains::TrainAssets>,
        viewer_rail::trains::TrainPlan,
    )>,
    pub unit_history: &'a mut viewer_unit_history::unit_history::History,
    pub building_history: &'a mut BuildingHistory,
    pub map_buildings: Option<&'a mut ModelPass>,
    pub unit_models: Option<&'a mut ModelPass>,
    pub unit_gates: Option<UnitGates>,
    pub visibility: viewer_foundation::mode_visibility::Visibility,
    pub mesh_limit: i32,
    pub movement_arrows: Option<&'a mut crate::movement_arrows::Player>,
    pub animated_text: Option<&'a mut viewer_map_text::animated_map_text::Player>,
    pub strikes: &'a mut viewer_models::strike_effects::Presentation,
    pub missile_clock: &'a mut Option<f32>,
    pub map_frame: Option<&'a mut ModelPass>,
    pub ambient: Option<&'a mut crate::mapframe::Presentation>,
    pub transition_time: f32,
    pub transition_delta: f32,
    pub transition_reset: bool,
    pub scale_delta: Option<f32>,
    pub province_frame: Option<&'a viewer_gpu::province_schedule::ProvinceFrame>,
    pub pose_tick: bool,
}

impl Presentation<'_> {
    #[expect(clippy::mutable_key_type, reason = "actor keys cache display data outside equality and ordering")]
    pub(super) fn step(
        self,
        camera: Camera,
        size: [u32; 2],
        animation_time: f32,
        rails_shown: bool,
        beside: impl FnOnce(f32) -> Option<Vec<viewer_models::strike_effects::Impact>>,
    ) -> BTreeSet<viewer_models::ActorAddress> {
        let Self {
            graphics,
            trains,
            unit_history,
            building_history,
            map_buildings,
            unit_models,
            unit_gates,
            visibility,
            mesh_limit,
            movement_arrows,
            animated_text,
            strikes,
            missile_clock,
            map_frame,
            ambient,
            transition_time,
            transition_delta,
            transition_reset,
            scale_delta,
            province_frame,
            pose_tick,
        } = self;
        let view_span = viewer_runtime::profiling::span("step_view");
        let visible = camera.visible_ground(size, MARGIN);
        let animation_offsets = wrap_offsets(visible, camera.map.x());
        drop(view_span);
        let walk = || {
            let _walk = Part::new("walk");
            if let Some((pass, assets, plan)) = trains
                && rails_shown
            {
                let _part = Part::new("trains");
                let _trains_span = viewer_runtime::profiling::span("step_trains");
                let field_span = viewer_runtime::profiling::span("train_field");
                pass.replace_field(&assets.library, plan.field(assets, animation_time));
                drop(field_span);
                if pose_tick {
                    let _animate_span = viewer_runtime::profiling::span("train_animate");
                    pass.animate(animation_time, visible, &animation_offsets);
                }
            }
            let mut gates = unit_gates.unwrap_or(UnitGates::OFF);
            if let Some(arrows) = &movement_arrows {
                gates.arrows = arrows.cutoff();
            }
            let gates = gates.for_mode(&visibility);
            let history_part = Part::new("history");
            let history_profile = viewer_runtime::profiling::thread_span("history_update");
            unit_history.set_transition_step(scale_delta, Some(transition_time));
            let models = unit_history.update_models_with_frame(
                camera,
                size,
                animation_time,
                gates,
                mesh_limit,
                move |time, steady| building_history.frame(camera, size, time, true, steady),
                province_frame,
            );
            drop(history_profile);
            drop(history_part);
            if let Some(arrows) = movement_arrows {
                let _part = Part::new("arrows");
                let _arrows_span = viewer_runtime::profiling::span("step_arrows");
                arrows.advance(
                    transition_delta,
                    transition_reset,
                    camera.height,
                    |province| unit_history.arrows_admitted(province),
                );
            }
            if let Some(text) = animated_text {
                let _part = Part::new("text");
                let _text_span = viewer_runtime::profiling::span("step_text");
                text.advance(camera, transition_time, province_frame);
            }
            if let Some(pass) = map_buildings {
                let _part = Part::new("buildings");
                let _buildings_span = viewer_runtime::profiling::span("step_buildings");
                if viewer_runtime::profile_writer::profiling() {
                    viewer_runtime::profiling::record_count(
                        "building_field_reused",
                        u64::from(models.buildings.is_none()),
                    );
                    viewer_runtime::profiling::record_count(
                        "building_field_updated",
                        u64::from(models.buildings.is_some()),
                    );
                }
                if let Some(placed) = models.buildings {
                    let _place_span = viewer_runtime::profiling::span("building_place");
                    pass.update_placed(placed, BUILDING_TILE);
                }
                if pose_tick && pass.has_instances() {
                    let _animate_span = viewer_runtime::profiling::span("building_animate");
                    let _animate_profile =
                        viewer_runtime::profiling::thread_span("building_animate");
                    pass.animate(animation_time, visible, &animation_offsets);
                }
            }
            if let Some(pass) = unit_models {
                let _part = Part::new("units");
                let _units_span = viewer_runtime::profiling::span("step_units");
                let place_span = viewer_runtime::profiling::span("unit_place");
                let place_profile = viewer_runtime::profiling::thread_span("unit_place");
                viewer_runtime::view_record::add(
                    "unit walk",
                    "placed",
                    models.units.standing.as_ref().map_or(0, Vec::len) as u64,
                );
                pass.update_moving(models.units, viewer_unit_history::unit_history::UNIT_TILE);
                drop(place_profile);
                drop(place_span);
                let clocks_span = viewer_runtime::profiling::span("unit_clocks");
                pass.set_clocks(unit_history.combat_clocks());
                drop(clocks_span);
                if pose_tick && pass.has_instances() {
                    let _animate_span = viewer_runtime::profiling::span("unit_animate");
                    let _animate_profile = viewer_runtime::profiling::thread_span("unit_animate");
                    pass.animate(animation_time, None, &[0.0]);
                }
            }
        };
        let joined = Part::new("join");
        walk();
        let explosions = beside(missile_clock.unwrap_or(animation_time));
        drop(joined);
        if let Some(explosions) = explosions {
            strikes.receive_explosions(&explosions, animation_time);
        }
        *missile_clock = Some(animation_time);
        let mut struck = BTreeSet::new();
        if let (Some(pass), Some(ambient)) = (map_frame, ambient) {
            let _part = Part::new("map_frame");
            let _map_frame_span = viewer_runtime::profiling::span("step_map_frame");
            let strike_span = viewer_runtime::profiling::span("strike_update");
            let (impacts, clocks) = strikes.update(camera, size, animation_time, |key| {
                pass.root_play_position(key)
            });
            drop(strike_span);
            let ambient_span = viewer_runtime::profiling::span("ambient_update");
            let placed = ambient.update_if_changed(
                camera,
                size,
                animation_time,
                graphics.map_table,
                !impacts.is_empty(),
            );
            drop(ambient_span);
            if let Some(mut placed) = placed {
                let key = |(mesh, instance): &(usize, viewer_models::ModelInstance)| {
                    let (seed, identity) = instance.animation_key();
                    (*mesh, seed, identity)
                };
                let place_span = viewer_runtime::profiling::span("map_frame_place");
                pass.set_hidden(hidden_map_frame_actors(
                    graphics,
                    placed.iter().map(key),
                    impacts
                        .iter()
                        .map(key)
                        .map(|key| (key, strikes.effect(key))),
                ));
                placed.extend(impacts);
                pass.update_placed(placed, 256.);
                drop(place_span);
            }
            let clocks_span = viewer_runtime::profiling::span("map_frame_clocks");
            pass.set_clocks(clocks);
            drop(clocks_span);
            if pose_tick {
                let _animate_span = viewer_runtime::profiling::span("map_frame_animate");
                pass.animate(animation_time, None, &[0.]);
            }
            struck.extend(pass.clock_actor_addresses());
        }
        struck
    }
}

pub(super) struct Beside {
    pub graphics: dashboard_core::protocol::MapGraphics,
    pub aircraft: Option<(
        ModelPass,
        Arc<viewer_aircraft::aircraft::AircraftAssets>,
        viewer_aircraft::aircraft::AircraftPlan,
    )>,
    pub sprawl: Option<ModelPass>,
    pub city_presentation: Option<viewer_buildings::sprawl::Presentation>,
    pub camera: Camera,
    pub size: [u32; 2],
    pub animation_time: f32,
    pub pose_tick: bool,
    pub records: Option<viewer_runtime::profiling::ThreadRecords>,
}

impl Beside {
    pub(super) fn step(mut self) -> Self {
        let Self { graphics, camera, size, animation_time, pose_tick, .. } = self;
        if let Some((pass, assets, plan)) = self.aircraft.as_mut() {
            let _part = Part::new("aircraft");
            let _aircraft_span = viewer_runtime::profiling::span("step_aircraft");
            let field_span = viewer_runtime::profiling::span("aircraft_field");
            let (mut field, hidden) = plan.field(
                assets,
                animation_time,
                &|mission| graphics.air_mission(mission),
                &|key| pass.root_play_position(key),
            );
            drop(field_span);
            let place_span = viewer_runtime::profiling::span("aircraft_place");
            pass.replace_field(&assets.library(), &mut field);
            pass.set_hidden(hidden);
            drop(place_span);
            if pose_tick {
                let _animate_span = viewer_runtime::profiling::span("aircraft_animate");
                let _animate_profile = viewer_runtime::profiling::thread_span("aircraft_animate");
                pass.animate(animation_time, None, &[0.]);
            }
        }
        let (sprawl, city_presentation) = (self.sprawl.as_mut(), self.city_presentation.as_mut());
        if let (Some(pass), Some(presentation)) = (sprawl, city_presentation) {
            let _part = Part::new("cities");
            let _cities_span = viewer_runtime::profiling::span("step_cities");
            let update_span = viewer_runtime::profiling::span("city_update");
            let placed = presentation.update(
                camera,
                size,
                viewer_models::draws_city_sprawl(&camera),
                animation_time,
            );
            viewer_runtime::view_record::add(
                "city sprawl",
                if placed.is_some() { "field_rebuilt" } else { "field_kept" },
                1,
            );
            if let Some(placed) = placed {
                let _place_span = viewer_runtime::profiling::span("city_place");
                viewer_runtime::view_record::add("city sprawl", "placed", placed.len() as u64);
                pass.update_placed(placed, viewer_buildings::sprawl::SPRAWL_TILE);
            }
            drop(update_span);
            let clocks_span = viewer_runtime::profiling::span("city_clocks");
            pass.set_clock_records(presentation.clock_records(), animation_time);
            drop(clocks_span);
            if pose_tick && pass.has_instances() {
                let _animate_span = viewer_runtime::profiling::span("city_animate");
                let _animate_profile = viewer_runtime::profiling::thread_span("city_animate");
                pass.animate(animation_time, None, &[0.0]);
            }
        }
        self.records = viewer_runtime::profiling::take_thread_records();
        self
    }
}

pub(super) struct EventSources<'a> {
    pub map_frame: Option<&'a ModelPass>,
    pub sprawl: Option<&'a ModelPass>,
    pub map_buildings: Option<&'a ModelPass>,
    pub unit_models: Option<&'a ModelPass>,
    pub aircraft: Option<&'a ModelPass>,
    pub trains: Option<&'a ModelPass>,
    pub player: Option<&'a ModelPass>,
}

pub(super) fn frame_events(
    sources: EventSources<'_>,
    graphics: &dashboard_core::protocol::MapGraphics,
    camera: &Camera,
    animation_time: f32,
    rails_shown: bool,
) -> Vec<viewer_models::entity_animation::Event> {
    let mut events = Vec::new();
    if animation_time <= 0.0 {
        return events;
    }
    let mut add =
        |pass: Option<&ModelPass>, layer_hidden: bool| {
            if let Some(pass) = pass {
                events.extend(pass.events.iter().map(|event| {
                    viewer_models::entity_animation::Event {
                        hidden: layer_hidden || pass.hides(event.key.actor()),
                        ..event.clone()
                    }
                }));
            }
        };
    add(sources.map_frame, false);
    add(sources.sprawl, !graphics.city_sprawl);
    add(sources.map_buildings, !graphics.buildings);
    add(sources.unit_models, !graphics.unit_figures());
    if viewer_aircraft::aircraft::draws(camera) {
        add(sources.aircraft, !graphics.aircraft());
    }
    if rails_shown {
        add(sources.trains, !graphics.supply_trains());
    }
    add(sources.player, false);
    events
}

use content_reader_mesh::mesh::MeshProducts as _;

use std::{collections::BTreeMap, io, sync::Arc};

use content_reader_layers::ResolvedLayers;
use content_reader_map::cities::Cities;
use content_reader_image::{IndexedImage, native::Decode};

use viewer_models::{
    entity_animation::{BUILDING_IDLE, Request, STOPPED},
    ClockRecord,
    ModelField,
    ModelInstance,
    ModelLibrary,
};
use viewer_gpu::{
    camera::Camera,
    province_admission::{Admission, province_boxes},
    province_map::{HeightField, ProvinceMap},
};

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub const SPRAWL_TILE: f32 = 64.0;

pub(crate) type DistanceField = Vec<u16>;

pub(crate) fn distance_to_edge(
    urban: &viewer_gpu::province_map::BitMask,
    width: usize,
    height: usize,
    cap: u16,
) -> DistanceField {
    let mut distance = vec![0u16; urban.len()];
    let mut frontier = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let index = y * width + x;
            if !urban.get(index).unwrap_or(false) {
                continue;
            }
            let edge = (-1i64..=1).any(|dy| {
                (-1i64..=1).any(|dx| {
                    if dx == 0 && dy == 0 {
                        return false;
                    }
                    let nx = x as i64 + dx;
                    let ny = y as i64 + dy;
                    if nx < 0 || ny < 0 || nx >= width as i64 || ny >= height as i64 {
                        return true;
                    }
                    !urban.get(ny as usize * width + nx as usize).unwrap_or(false)
                })
            });
            if edge {
                distance[index] = 1;
                frontier.push(index);
            }
        }
    }
    let mut step = 1u16;
    while !frontier.is_empty() && step < cap {
        step += 1;
        let mut next = Vec::new();
        for index in frontier {
            let x = index % width;
            let y = index / width;
            for dy in -1i64..=1 {
                for dx in -1i64..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let nx = x as i64 + dx;
                    let ny = y as i64 + dy;
                    if nx < 0 || ny < 0 || nx >= width as i64 || ny >= height as i64 {
                        continue;
                    }
                    let neighbour = ny as usize * width + nx as usize;
                    if urban.get(neighbour).unwrap_or(false) && distance[neighbour] == 0 {
                        distance[neighbour] = step;
                        next.push(neighbour);
                    }
                }
            }
        }
        frontier = next;
    }
    for (index, value) in distance.iter_mut().enumerate() {
        if urban.get(index).unwrap_or(false) && *value == 0 {
            *value = cap;
        }
    }
    distance
}

pub(crate) fn sample_stride(pixel_step: u32) -> usize {
    pixel_step.max(1) as usize
}

fn city_roll(province: u32, x: u32, z: u32) -> u32 {
    fn mix(seed: u32, a: u32, b: u32, c: u32) -> u32 {
        let value = seed.wrapping_mul(a);
        let value = (value ^ (value >> 8)).wrapping_add(b);
        let value = (value ^ (value << 8)).wrapping_mul(c);
        value ^ (value >> 8)
    }
    let seed = province.wrapping_mul(x).wrapping_mul(z);
    let a = mix(seed, 0x7eb8_da44, 0x10d8_365e, 0x6d22_f31b);
    let b = mix(seed, 0x205a_d647, 0xb4f3_c315, 0x387a_9f3a);
    let value = a.wrapping_sub(b.wrapping_mul(0x4ad6_85b3));
    let value = (value ^ (value >> 8)).wrapping_add(0x68e3_1da4);
    let value = (value ^ (value << 8)).wrapping_mul(0x1b56_c4e9);
    let value = (value ^ (value >> 8)).wrapping_mul(0x92d6_8ca2);
    value ^ (value >> 8)
}

fn city_height(heights: &HeightField<'_>, x: f32, z: f32) -> f32 {
    let x = x - 0.5;
    let z = z - 0.5;
    let ix = (x as i32).clamp(0, heights.width as i32 - 2) as usize;
    let iz = (z as i32).clamp(0, heights.height as i32 - 2) as usize;
    let tx = x - ix as f32;
    let tz = z - iz as f32;
    let at = |x: usize, z: usize| {
        f32::from(heights.values[(heights.height as usize - 1 - z) * heights.width as usize + x])
    };
    let low = at(ix, iz) + (at(ix + 1, iz) - at(ix, iz)) * tx;
    let high = at(ix, iz + 1) + (at(ix + 1, iz + 1) - at(ix, iz + 1)) * tx;
    ((low + (high - low) * tz) * 0.1).max(9.5)
}

#[derive(Clone, Debug, PartialEq)]
pub struct SprawlBuilding {
    pub entity: String,
    pub position: [f32; 3],
    pub rotation: f32,
    pub province: u32,
    pub owner: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SprawlPlan {
    pub buildings: Vec<SprawlBuilding>,
    pub urban_pixels: usize,
    pub samples: usize,
    pub entities: Vec<String>,
    pub bounds: BTreeMap<u32, [f32; 4]>,
}

pub fn generate(
    cities: &Cities,
    style: &IndexedImage,
    urban: &viewer_gpu::province_map::BitMask,
    heights: &HeightField<'_>,
    provinces: &[u32],
    rivers: &IndexedImage,
) -> io::Result<SprawlPlan> {
    let width = style.width as usize;
    let height = style.height as usize;
    if width < 2
        || height < 2
        || urban.len() != width * height
        || provinces.len() != urban.len()
        || rivers.indices.len() != urban.len()
        || rivers.width != style.width
        || rivers.height != style.height
        || heights.width != style.width
        || heights.height != style.height
        || heights.values.len() != urban.len()
    {
        return Err(invalid(
            "city style, terrain, rivers, provinces and heights must share a grid",
        ));
    }
    let distance = distance_to_edge(urban, width, height, 100);
    let step_x = sample_stride(cities.pixel_step_x);
    let step_z = sample_stride(cities.pixel_step_y);
    let index = |x: usize, z: usize| (height - 1 - z) * width + x;
    let eligible = |x: usize, z: usize| {
        if !urban.get(index(x, z)).unwrap_or(false) {
            return false;
        }
        if step_x < x
            && step_z < z
            && x < width.saturating_sub(step_x)
            && z < height.saturating_sub(step_z)
        {
            for nz in z - step_z..z + step_z {
                for nx in x - step_x..x + step_x {
                    if rivers.indices[index(nx, nz)] < 254 {
                        return false;
                    }
                }
            }
        }
        true
    };
    let mut plan = SprawlPlan {
        urban_pixels: urban.count_ones(),
        bounds: province_boxes(&ProvinceMap {
            width: style.width,
            height: style.height,
            ids: provinces,
        }),
        ..SprawlPlan::default()
    };
    let mut candidates = BTreeMap::new();
    for z in (0..height).step_by(step_z) {
        for x in (0..width).step_by(step_x) {
            if !eligible(x, z) {
                continue;
            }
            plan.samples += 1;
            let i = index(x, z);
            let Some(group) = cities.group_for(style.indices[i]) else {
                continue;
            };
            let Some(building) = group
                .building_for(u32::from(distance[i]))
                .filter(|building| !building.meshes.is_empty())
            else {
                continue;
            };
            let roll = city_roll(provinces[i], x as u32, z as u32);
            let entity = &building.meshes[((roll & 0x7fff_ffff) as usize) % building.meshes.len()];
            candidates.insert((x, z), (entity, roll, group.density as f32, distance[i]));
        }
    }
    let mut seen = BTreeMap::new();
    for (&(x, z), &(entity, roll, density, ring)) in &candidates {
        let mut dx = 0.0;
        let mut dz = 0.0;
        if density != 0.0 {
            for oz in [-1isize, 0, 1] {
                for ox in [-1isize, 0, 1] {
                    if ox == 0 && oz == 0 {
                        continue;
                    }
                    let nz = z as isize + oz * step_z as isize;
                    if nz < 0 || nz >= height as isize {
                        continue;
                    }
                    let nx = (x as isize + ox * step_x as isize).rem_euclid(width as isize);
                    if let Some(&(_, _, _, weight)) = candidates.get(&(nx as usize, nz as usize)) {
                        dx += (ox * step_x as isize) as f32 * f32::from(weight);
                        dz += (oz * step_z as isize) as f32 * f32::from(weight);
                    }
                }
            }
            if dx != 0.0 || dz != 0.0 {
                let length = (dx * dx + dz * dz).sqrt();
                dx /= length;
                dz /= length;
            }
            let amount = density / f32::from(ring.max(1));
            dx *= amount;
            dz *= amount;
        }
        let world_x = x as f32 + dx;
        let world_z = z as f32 + dz;
        if world_x < 0.0
            || world_z < 0.0
            || world_x >= width as f32
            || world_z >= height as f32
            || !eligible(world_x as usize, world_z as usize)
        {
            continue;
        }
        if seen.insert(entity.clone(), ()).is_none() {
            plan.entities.push(entity.clone());
        }
        plan.buildings.push(SprawlBuilding {
            entity: entity.clone(),
            position: [world_x, city_height(heights, world_x, world_z), world_z],
            rotation: (roll & 3) as f32 * std::f32::consts::FRAC_PI_2,
            province: provinces[index(x, z)],
            owner: match provinces[index(world_x as usize, world_z as usize)] {
                0 => provinces[index(x, z)],
                owner => owner,
            },
        });
    }
    Ok(plan)
}

pub struct Sprawl {
    pub library: ModelLibrary,
    pub field: ModelField,
    pub plan_summary: SprawlSummary,
    presentation: Presentation,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Damage {
    health: map_display_data::value_index::ValueIndex<u32, Option<i64>>,
    pub refused: Option<String>,
}

impl Damage {
    pub(super) fn from_fold(
        health: map_display_data::value_index::ValueIndex<u32, Option<i64>>,
        refused: Option<String>,
    ) -> Self {
        Self { health, refused }
    }

    fn differs(&self, other: &Self) -> bool {
        if self.refused != other.refused || self.health.len() != other.health.len() {
            return true;
        }
        let mut differs = false;
        self.health.visit_changes(&other.health, |_, _, _| differs = true);
        differs
    }

    pub(super) fn display(&self) -> map_display_data::buildings::CityDamage {
        map_display_data::buildings::CityDamage {
            health: self.health.clone(),
            refused: self.refused.clone(),
        }
    }

    pub fn from_display(value: &map_display_data::buildings::CityDamage) -> Self {
        Self {
            health: value.health.clone(),
            refused: value.refused.clone(),
        }
    }
}

pub fn average_health(level: i16, healthy_level: i16, partial_health: i64) -> i64 {
    let exceptional =
        |value: i64| (value as u64).wrapping_add(0x7fff_ffff_ffff_fffe) >= 0xffff_ffff_ffff_fffd;
    if level == 0 {
        return 0;
    }
    if level == healthy_level {
        return 100_000;
    }
    let partial = if exceptional(partial_health) {
        0xffff_ffff
    } else {
        partial_health.wrapping_mul(100_000) / 10_000_000
    };
    let total = partial.wrapping_add(i64::from(healthy_level) * 100_000);
    if exceptional(total) {
        0xffff_ffff
    } else {
        total.wrapping_mul(100_000) / (i64::from(level) * 100_000)
    }
}

#[derive(Clone)]
struct City {
    province: u32,
    bounds: [f32; 4],
    mesh: usize,
    instance: ModelInstance,
    idle_holds: bool,
}

#[derive(Clone)]
pub struct Presentation {
    cities: Arc<[City]>,
    damaged: i64,
    destroyed: i64,
    damage: Arc<Damage>,
    view: Option<(Camera, [u32; 2], bool)>,
    groups: Arc<[CityGroup]>,
    admitted: Vec<bool>,
    active: Vec<usize>,
    actors: Vec<Option<Actor>>,
    damage_changed: bool,
    clocks_changed: bool,
    clock_records: Arc<[ClockRecord]>,
    placed: Option<Vec<(usize, ModelInstance)>>,
    last_time: Option<f32>,
}

#[derive(Clone)]
struct CityGroup {
    bounds: [f32; 4],
    cities: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
struct Actor {
    start: f32,
    state: &'static str,
    requests: Arc<Vec<Request>>,
    visible: bool,
}

impl Presentation {
    fn new(cities: Vec<City>, damaged: i64, destroyed: i64) -> Self {
        let mut groups = Vec::<CityGroup>::new();
        let mut boxes = BTreeMap::new();
        for (index, city) in cities.iter().enumerate() {
            let group = *boxes
                .entry(city.bounds.map(f32::to_bits))
                .or_insert_with(|| {
                    groups.push(CityGroup {
                        bounds: city.bounds,
                        cities: Vec::new(),
                    });
                    groups.len() - 1
                });
            groups[group].cities.push(index);
        }
        Self {
            actors: vec![None; cities.len()],
            admitted: vec![false; groups.len()],
            groups: groups.into(),
            active: Vec::new(),
            cities: cities.into(),
            damaged,
            destroyed,
            damage: Arc::default(),
            damage_changed: true,
            clocks_changed: true,
            clock_records: Arc::default(),
            view: None,
            placed: None,
            last_time: None,
        }
    }

    pub fn set_shared_damage(&mut self, damage: &Arc<Damage>) {
        if !Arc::ptr_eq(&self.damage, damage) {
            if self.damage.differs(damage) {
                self.damage_changed = true;
                self.clocks_changed = true;
            }
            self.damage = Arc::clone(damage);
        }
        self.view = None;
    }

    pub fn advance_shared(&mut self, damage: &Arc<Damage>) {
        self.advance_with(|scene| scene.set_shared_damage(damage));
    }

    fn advance_with(&mut self, install: impl FnOnce(&mut Self)) {
        if let (Some((camera, size, enabled)), Some(time)) = (self.view, self.last_time) {
            install(self);
            let placed = self.placed.take();
            self.update(camera, size, enabled, time);
            self.damage_changed = self.placed != placed;
            self.placed = placed;
        }
    }

    fn state(&self, province: u32) -> Option<&'static str> {
        let Some(&health) = self.damage.health.get(&province)?.as_ref() else {
            return Some("idle");
        };
        if health >= self.damaged {
            Some("idle")
        } else if health < self.destroyed {
            Some("burning")
        } else {
            Some("damaged")
        }
    }

    pub fn thresholds(&self) -> (i64, i64) {
        (self.damaged, self.destroyed)
    }

    pub fn update(
        &mut self,
        camera: Camera,
        size: [u32; 2],
        enabled: bool,
        time: f32,
    ) -> Option<Vec<(usize, ModelInstance)>> {
        if self.last_time.is_some_and(|last| time < last) {
            self.reset();
        }
        self.last_time = Some(time);
        let view = (camera, size, enabled);
        let first = self.view.is_none();
        if self.view == Some(view) {
            return None;
        }
        let mut membership_changed = false;
        if self.view != Some(view) {
            let admission = Admission::new(camera, size);
            for (group, admitted) in self.groups.iter().zip(&mut self.admitted) {
                let shown = enabled && admission.admits(group.bounds);
                if *admitted == shown {
                    continue;
                }
                *admitted = shown;
                membership_changed = true;
                viewer_runtime::view_record::add(
                    "city sprawl",
                    if shown { "history_groups_admitted" } else { "history_groups_let_go" },
                    1,
                );
                if !shown {
                    for &index in &group.cities {
                        if let Some(actor) = &mut self.actors[index] {
                            let skipped = self.cities[index].idle_holds
                                && actor
                                    .requests
                                    .last()
                                    .is_some_and(|request| request.state == "idle");
                            if !skipped {
                                Arc::make_mut(&mut actor.requests).push(Request {
                                    time: time - actor.start,
                                    phase_time: None,
                                    state: "idle".into(),
                                });
                            }
                            actor.state = "idle";
                            actor.visible = false;
                        }
                    }
                }
            }
        }
        self.view = Some(view);
        if !first && !membership_changed && !self.damage_changed {
            return None;
        }
        self.damage_changed = false;
        self.clocks_changed = true;
        if membership_changed {
            self.active.clear();
            for (group, &admitted) in self.groups.iter().zip(&self.admitted) {
                if admitted {
                    self.active.extend_from_slice(&group.cities);
                }
            }
            self.active.sort_unstable();
        }
        let mut placed = Vec::with_capacity(self.active.len());
        let mut last_province: Option<(u32, Option<&'static str>)> = None;
        for &index in &self.active {
            let city = &self.cities[index];
            let mut instance = city.instance;
            let state = match last_province {
                Some((province, cached)) if province == city.province => cached,
                _ => {
                    let computed = self.state(city.province);
                    last_province = Some((city.province, computed));
                    computed
                }
            };
            if let Some(state) = state {
                let actor = self.actors[index].get_or_insert_with(|| Actor {
                    start: time,
                    state,
                    visible: true,
                    requests: Arc::new(if state == "idle" {
                        Vec::new()
                    } else {
                        vec![Request {
                            time: 0.0,
                            phase_time: None,
                            state: state.into(),
                        }]
                    }),
                });
                if actor.state != state {
                    Arc::make_mut(&mut actor.requests).push(Request {
                        time: time - actor.start,
                        phase_time: None,
                        state: state.into(),
                    });
                    actor.state = state;
                }
                instance.animation = BUILDING_IDLE;
            }
            if let Some(actor) = &mut self.actors[index] {
                actor.visible = true;
            }
            placed.push((city.mesh, instance));
        }
        if viewer_runtime::view_record::on() {
            use viewer_runtime::view_record::add;
            add("city sprawl", "history_groups", self.groups.len() as u64);
            add("city sprawl", "history_active", self.active.len() as u64);
            add("city sprawl", "history_walked", 1);
        }
        if self.placed.as_ref() == Some(&placed) {
            viewer_runtime::view_record::add("city sprawl", "field_same_placement", 1);
            return None;
        }
        self.placed = Some(placed.clone());
        Some(placed)
    }

    pub fn clock_records(&mut self) -> &Arc<[ClockRecord]> {
        if std::mem::take(&mut self.clocks_changed) {
            let _span = viewer_gpu::profiling::span("city_clock_records");
            viewer_runtime::view_record::add("city sprawl", "clock_records_rebuilt", 1);
            self.clock_records = self
                .active
                .iter()
                .filter_map(|&index| {
                    let city = &self.cities[index];
                    let actor = self.actors[index].as_ref()?;
                    if !self.damage.health.contains_key(&city.province) {
                        return None;
                    }
                    Some(ClockRecord {
                        key: (
                            city.mesh,
                            city.instance.animation_seed,
                            city.instance.animation_identity,
                        ),
                        start: actor.start,
                        requests: Arc::clone(&actor.requests),
                    })
                })
                .collect::<Vec<_>>()
                .into();
        }
        &self.clock_records
    }

    pub fn reset(&mut self) {
        self.actors.fill(None);
        self.admitted.fill(false);
        self.active.clear();
        self.damage_changed = true;
        self.clocks_changed = true;
        self.clock_records = Arc::default();
        self.placed = None;
        self.view = None;
        self.last_time = None;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SprawlSummary {
    pub urban_pixels: usize,
    pub samples: usize,
    pub placed: usize,
    pub entities: usize,
    pub meshes: usize,
}

impl Sprawl {
    pub fn load(
        layers: &ResolvedLayers,
        decode: Decode,
        plan: &SprawlPlan,
        defines: &content_reader_defines::defines::Defines,
        warnings: &mut Vec<String>,
    ) -> io::Result<Self> {
        let roster = layers.descriptor_roster()?;
        warnings.extend(
            roster
                .unreadable
                .iter()
                .map(|file| format!("City sprawl descriptor unavailable: {file}")),
        );
        let (refused, entities): (Vec<&String>, Vec<&String>) = plan
            .entities
            .iter()
            .partition(|entity| roster.unreadable_names.contains_key(*entity));
        if !refused.is_empty() {
            warnings.push(format!(
                "City sprawl entities a descriptor file that does not parse may declare are not drawn: {}",
                refused
                    .iter()
                    .map(|entity| format!("{entity} ({})", roster.unreadable_names[*entity]))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        let entities: Vec<String> = entities.into_iter().cloned().collect();
        let mut model_warnings = Vec::new();
        let mut library = ModelLibrary::load(
            layers,
            decode,
            roster.descriptor_job().view(),
            &entities,
            &mut model_warnings,
        )?;
        let recorded = layers.recorded_descriptor_roster()?;
        let (from_recording, refused): (Vec<String>, Vec<String>) =
            refused.into_iter().cloned().partition(|entity| {
                recorded.as_ref().is_some_and(|recorded| {
                    !recorded.unreadable_names.contains_key(entity)
                        && recorded.has_entity(entity)
                })
            });
        if !from_recording.is_empty() {
            library.merge(ModelLibrary::load_recorded(
                layers,
                decode,
                None,
                &from_recording,
                |entity| format!("a descriptor that does not parse may declare {entity}"),
            )?);
        }
        for entity in refused.iter().chain(
            entities
                .iter()
                .filter(|entity| library.slot(entity).is_none()),
        ) {
            layers.note_refused(format!("model entity {entity}"));
        }
        warnings.extend(model_warnings.into_iter().map(|(_, message)| message));
        let idle_holds = |slot: usize| {
            library.rig(slot).nodes.first().is_none_or(|root| {
                root.clips
                    .iter()
                    .filter(|clip| clip.state.name == "idle")
                    .all(|clip| {
                        clip.state.looping
                            || clip
                                .state
                                .next_state
                                .as_deref()
                                .is_none_or(|next| next == "idle")
                    })
            })
        };
        let mut placed = Vec::with_capacity(plan.buildings.len());
        let mut cities = Vec::with_capacity(plan.buildings.len());
        for (id, building) in plan.buildings.iter().enumerate() {
            let Some(slot) = library.slot(&building.entity) else {
                continue;
            };
            let instance = ModelInstance {
                position: building.position,
                rotation: building.rotation,
                scale: 1.0,
                pitch: 0.0,
                train_clip: [0.0; 4],
                animation: STOPPED,
                animation_seed: id as u32,
                animation_identity: 1,
                ..ModelInstance::default()
            };
            placed.push((slot, instance));
            if let Some(&bounds) = plan.bounds.get(&building.owner) {
                cities.push(City {
                    province: building.province,
                    bounds,
                    mesh: slot,
                    instance,
                    idle_holds: idle_holds(slot)
                        && library
                            .alternatives
                            .get(&slot)
                            .is_none_or(|&recorded| idle_holds(recorded)),
                });
            } else {
                warnings.push(format!("City sprawl entity {}: 1 particle actor refused; province {} has no bitmap box", building.entity, building.owner));
            }
        }
        let summary = SprawlSummary {
            urban_pixels: plan.urban_pixels,
            samples: plan.samples,
            placed: placed.len(),
            entities: plan.entities.len(),
            meshes: library.meshes.len(),
        };
        Ok(Self {
            field: ModelField::build(&library, placed, SPRAWL_TILE),
            library,
            plan_summary: summary,
            presentation: Presentation::new(
                cities,
                defines.fixed5("NGraphics", "CITY_DAMAGED_THRESHOLD")?,
                defines.fixed5("NGraphics", "CITY_DESTROYED_THRESHOLD")?,
            ),
        })
    }

    pub fn presentation(&self) -> Presentation {
        self.presentation.clone()
    }
}

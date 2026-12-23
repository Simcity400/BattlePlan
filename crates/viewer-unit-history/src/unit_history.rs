
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use viewer_unit_reads::counter_move::{AtHead, Position, SharedMovement};
use viewer_gpu::province_admission::province_boxes;
use viewer_gpu::province_map::ProvinceMap;
use viewer_gpu::province_schedule::{FrameRestore, ProvinceFrame, Shared};
use viewer_runtime::unit_handle::Unit;

use viewer_scene_base::mesh_budget::{Budget, Interleaved};
use viewer_models::{ModelField, ModelInstance, ModelLibrary};
use viewer_gpu::{camera::Camera, province_schedule::Update};
use viewer_unit_reads::model_admission::Gates;

pub mod naval;
pub mod naval_combat;
mod provinces;
use provinces::Provinces;
pub use naval::Sources as NavalSources;

pub const MESH_FORWARD_OFFSET: f32 = std::f32::consts::FRAC_PI_2;

pub const UNIT_TILE: f32 = 128.0;

#[derive(Clone, Copy)]
pub struct ModelSet<'a> {
    pub library: &'a std::sync::RwLock<ModelLibrary>,
    pub gates: Gates,
    pub bounds: &'a Arc<BTreeMap<u32, [f32; 4]>>,
}

impl ModelSet<'_> {
    pub fn library(&self) -> std::sync::RwLockReadGuard<'_, ModelLibrary> {
        self.library.read().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

pub trait UnitScene {
    fn set_unit_models(&mut self, device: &wgpu::Device, assets: ModelSet<'_>, field: Field, steady: bool) -> std::io::Result<()>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Land,
    Ship,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub province: u32,
    pub identity: u64,
    pub part: u32,
    pub order: u32,
    pub occupant: u64,
    pub kind: Kind,
    pub mesh: usize,
    pub instance: ModelInstance,
    pub origin: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LandFigure {
    pub province: u32,
    pub order: u32,
    pub mesh: usize,
    pub instance: ModelInstance,
}

type Slot = (Kind, u64);

impl Target {
    fn slot(self) -> Slot {
        (self.kind, self.identity)
    }
}

#[derive(Clone, Default)]
pub struct Field {
    pub models: ModelField,
    pub targets: Targets,
    pub raids: Vec<(usize, ModelInstance)>,
    pub naval: NavalSources,
}

type Parts = BTreeMap<u32, Target>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Targets(Arc<PreparedTargets>);

#[derive(Debug, Default, PartialEq)]
struct PreparedTargets {
    placed: Vec<Target>,
    provinces: BTreeMap<u32, Arc<ProvinceTargets>>,
}

#[derive(Debug, Default, PartialEq)]
struct ProvinceTargets {
    slots: BTreeMap<Slot, Parts>,
    lands: Arc<[(u32, Slot)]>,
}

impl From<Vec<Target>> for Targets {
    fn from(placed: Vec<Target>) -> Self {
        let mut provinces = BTreeMap::<u32, ProvinceTargets>::new();
        for &target in &placed {
            provinces
                .entry(target.province)
                .or_default()
                .slots
                .entry(target.slot())
                .or_default()
                .insert(target.part, target);
        }
        for province in provinces.values_mut() {
            let mut lands: Vec<_> = province
                .slots
                .iter()
                .filter(|(slot, _)| slot.0 == Kind::Land)
                .map(|(slot, parts)| (parts.first_key_value().unwrap().1.order, *slot))
                .collect();
            lands.sort_unstable();
            province.lands = lands.into();
        }
        Self(Arc::new(PreparedTargets {
            placed,
            provinces: provinces
                .into_iter()
                .map(|(id, targets)| (id, Arc::new(targets)))
                .collect(),
        }))
    }
}

impl std::ops::Deref for Targets {
    type Target = [Target];

    fn deref(&self) -> &Self::Target {
        &self.0.placed
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Part {
    target: Target,
    epoch: u32,
    identity: u32,
    graphics: Vec<u8>,
}

impl Part {
    fn new(target: Target, identity: &mut u32, steady: bool) -> Self {
        *identity = identity.wrapping_add(1);
        Self {
            target,
            epoch: if steady { 0 } else { *identity },
            identity: *identity,
            graphics: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Entity {
    kind: Kind,
    scale: f32,
    shrinking: bool,
    parts: BTreeMap<u32, Part>,
}

impl Entity {
    fn shrink(&mut self, delta: f32, gates: Gates) -> bool {
        if self.scale <= 0.0 {
            return false;
        }
        let speed = match self.kind {
            Kind::Land => gates.scale_down,
            Kind::Ship => gates.ship_scale_down,
        };
        self.scale = (self.scale - delta * speed).max(0.0);
        self.shrinking = true;
        true
    }

    fn placed(&self) -> impl Iterator<Item = (usize, ModelInstance)> + '_ {
        self.parts.values().map(|part| {
            let mut instance = part.target.instance;
            instance.animation_epoch = part.epoch;
            instance.animation_identity = part.identity;
            instance.scale = if self.shrinking && self.kind == Kind::Land {
                self.scale
            } else {
                instance.scale * self.scale
            };
            if self.kind == Kind::Ship {
                instance.position = std::array::from_fn(|axis| {
                    let root = part.target.origin[axis];
                    root + (instance.position[axis] - root) * self.scale
                });
            }
            (part.target.mesh, instance)
        })
    }

    fn scaling(&self, frame: Frame) -> bool {
        if frame.whole {
            return false;
        }
        if self.shrinking {
            let speed = match self.kind {
                Kind::Land => frame.gates.scale_down,
                Kind::Ship => frame.gates.ship_scale_down,
            };
            self.scale <= 0.0 || speed > 0.0
        } else {
            self.scale < 1.0 && frame.gates.scale_up > 0.0
        }
    }
}

const MOTION_SLACK: f32 = 1e-3;

#[derive(Clone, Copy)]
struct Frame {
    delta: f32,
    scale_delta: f32,
    gates: Gates,
    shown: [bool; 2],
    arrows: bool,
    steady: bool,
    whole: bool,
}

#[derive(Clone, Copy, Debug)]
struct CandidateCap {
    allowance: usize,
    remaining: usize,
    admitted: usize,
    completed: usize,
    carried: usize,
    exhausted: bool,
}

impl CandidateCap {
    fn new(allowance: usize) -> Self {
        Self {
            allowance,
            remaining: allowance,
            admitted: 0,
            completed: 0,
            carried: 0,
            exhausted: false,
        }
    }

    fn stats(self) -> viewer_runtime::frame_budget::ActorTurnStats {
        viewer_runtime::frame_budget::ActorTurnStats {
            allowance: self.allowance,
            admitted: self.admitted,
            completed: self.completed,
            carried: self.carried,
            exhausted: self.exhausted,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Province {
    shown: [bool; 2],
    arrows: bool,
    entities: BTreeMap<Slot, Entity>,
    lands: Arc<[(u32, Slot)]>,
    land_cursor: u32,
    land_passes: u64,
    land_visits: BTreeMap<Slot, u64>,
    due_pass: u64,
    quiet: bool,
}

impl Province {
    #[expect(clippy::too_many_arguments, reason = "province targets, naval formations, frame state, epoch, mesh budget, fixed candidate cap, and land creation queue")]
    fn visit<'a>(
        &mut self,
        targets: Option<&BTreeMap<Slot, Parts>>,
        formations: impl Clone + Iterator<Item = &'a naval::Formation>,
        frame: Frame,
        epoch: &mut u32,
        budget: &mut Budget,
        mut cap: Option<&mut CandidateCap>,
        mut queue: impl FnMut(Slot, bool),
    ) {
        let placed = |slot: &Slot| {
            targets.is_some_and(|targets| targets.contains_key(slot))
                || formations
                    .clone()
                    .any(|formation| *slot == (Kind::Ship, formation.identity))
        };
        let was = self.shown;
        let (mut whole, mut held) = (true, false);
        if frame.shown[Kind::Land as usize] {
            let allowance = budget.remaining();
            if allowance == 0 && budget.holding() {
                let owed = self.lands.iter().filter(|(_, slot)| !self.entities.contains_key(slot)).count();
                if owed > 0 {
                    whole = false;
                }
                budget.hold(owed);
                if let Some(cap) = cap.as_deref_mut() {
                    cap.carried += owed;
                }
            }
            if allowance != 0 && cap.as_deref().is_some_and(|cap| cap.remaining == 0) {
                let owed = self.lands.iter().filter(|(_, slot)| !self.entities.contains_key(slot)).count();
                if owed > 0 {
                    whole = false;
                }
                budget.cut();
                budget.hold(owed);
                if let Some(cap) = cap.as_deref_mut() {
                    cap.exhausted = true;
                    cap.carried += owed;
                }
            } else if allowance != 0 {
                self.land_passes += 1;
                let lands = Arc::clone(&self.lands);
                let mut queued = 0;
                let mut cut = lands.len();
                let start = lands.partition_point(|&(order, _)| order < self.land_cursor);
                for step in 0..lands.len() {
                    let (order, slot) = lands[(start + step) % lands.len()];
                    if queued >= allowance {
                        whole = false;
                        cut = step;
                        break;
                    }
                    if let Some(cap) = cap.as_deref_mut() {
                        if cap.remaining == 0 {
                            whole = false;
                            cut = step;
                            self.land_cursor = order;
                            cap.exhausted = true;
                            budget.cut();
                            let owed = (step..lands.len())
                                .filter(|&rest| {
                                    let (_, slot) = lands[(start + rest) % lands.len()];
                                    !self.entities.contains_key(&slot)
                                })
                                .count();
                            budget.hold(owed);
                            cap.carried += owed;
                            break;
                        }
                        cap.remaining -= 1;
                        cap.admitted += 1;
                    }
                    self.land_cursor = order;
                    let visits = *self.land_visits.entry(slot).or_insert(self.land_passes - 1);
                    if frame.steady
                        || self.land_passes.saturating_sub(visits) > 99
                        || !self.entities.contains_key(&slot)
                    {
                        self.land_visits.insert(slot, self.land_passes);
                        queued += 1;
                        queue(slot, was[Kind::Land as usize]);
                    }
                }
                for step in cut..lands.len() {
                    let (_, slot) = lands[(start + step) % lands.len()];
                    if let Some(visits) = self.land_visits.get_mut(&slot) {
                        *visits += 1;
                    }
                }
            }
        }
        self.land_visits.retain(|slot, _| placed(slot));
        let before = self.entities.len();
        self.entities.retain(|slot, entity| {
            let kind = slot.0 as usize;
            if frame.whole {
                return frame.shown[kind] && placed(slot);
            }
            if !frame.shown[kind] {
                return (!was[kind] || entity.shrink(frame.scale_delta, frame.gates))
                    && entity.shrink(frame.scale_delta, frame.gates);
            }
            placed(slot) || (!was[kind] && entity.shrink(frame.scale_delta, frame.gates))
        });
        viewer_runtime::view_record::add("unit models", "history_destroyed", (before - self.entities.len()) as u64);
        for (&slot, parts) in targets.into_iter().flatten() {
            let kind = slot.0 as usize;
            if !frame.shown[kind] {
                continue;
            }
            if slot.0 == Kind::Land {
                if let Some(entity) = self.entities.get_mut(&slot) {
                    for (&index, &target) in parts {
                        if let Some(part) = entity.parts.get_mut(&index) {
                            let mesh = part.target.mesh;
                            part.target = target;
                            part.target.mesh = mesh;
                        }
                    }
                    entity.shrinking = false;
                    entity.scale = if frame.whole {
                        1.0
                    } else {
                        (entity.scale + frame.scale_delta * frame.gates.scale_up).min(1.0)
                    };
                }
                continue;
            }
            let entity = self.entities.entry(slot).or_insert_with(|| Entity {
                kind: slot.0,
                scale: if frame.whole || was[kind] { 1.0 } else { 0.0 },
                shrinking: false,
                parts: BTreeMap::new(),
            });
            entity.parts.retain(|part, _| parts.contains_key(part));
            for (&index, &target) in parts {
                let replace = entity.parts.get(&index).is_none_or(|part| {
                    part.target.mesh != target.mesh || part.target.occupant != target.occupant
                });
                if replace {
                    if index != 0 {
                        entity.parts.remove(&index);
                    }
                    if let Some(cap) = cap.as_deref_mut() {
                        if cap.remaining == 0 {
                            cap.exhausted = true;
                            cap.carried += 1;
                            budget.cut();
                            budget.hold(1);
                            held = true;
                            continue;
                        }
                        cap.remaining -= 1;
                        cap.admitted += 1;
                    }
                    if !budget.take() {
                        held = true;
                        continue;
                    }
                    entity
                        .parts
                        .insert(index, Part::new(target, epoch, frame.steady));
                    if let Some(cap) = cap.as_deref_mut() {
                        cap.completed += 1;
                    }
                } else if let Some(part) = entity.parts.get_mut(&index) {
                    part.target = target;
                }
            }
            entity.shrinking = false;
            entity.scale = if frame.whole {
                1.0
            } else {
                (entity.scale + frame.scale_delta * frame.gates.scale_up).min(1.0)
            };
        }
        for formation in formations {
            let entity = self
                .entities
                .entry((Kind::Ship, formation.identity))
                .or_insert_with(|| Entity {
                    kind: Kind::Ship,
                    scale: if frame.whole || was[Kind::Ship as usize] {
                        1.0
                    } else {
                        0.0
                    },
                    shrinking: false,
                    parts: BTreeMap::new(),
                });
            formation.update(entity, frame, epoch, budget);
            entity.shrinking = false;
            entity.scale = if frame.whole {
                1.0
            } else {
                (entity.scale + frame.scale_delta * frame.gates.scale_up).min(1.0)
            };
        }
        self.arrows = frame.arrows;
        self.settle(frame, targets, whole, held);
    }

    fn step_cursor(&mut self) {
        if self.lands.is_empty() {
            return;
        }
        let start = self
            .lands
            .partition_point(|&(order, _)| order < self.land_cursor);
        self.land_cursor = self.lands[(start + self.lands.len() - 1) % self.lands.len()].0;
    }

    fn settle(
        &mut self,
        frame: Frame,
        targets: Option<&BTreeMap<Slot, Parts>>,
        whole: bool,
        held: bool,
    ) {
        self.quiet = whole
            && !held
            && !frame.steady
            && self.entities.iter().all(|(slot, entity)| {
                targets.is_some_and(|targets| targets.contains_key(slot))
                    && frame.shown[slot.0 as usize]
                    && entity.scale >= 1.0
                    && !entity.shrinking
            })
            && (!frame.shown[Kind::Land as usize]
                || (self.land_visits.len() == self.lands.len()
                    && self
                        .lands
                        .iter()
                        .all(|(_, slot)| self.entities.contains_key(slot))));
        self.due_pass = self
            .land_visits
            .values()
            .min()
            .map_or(u64::MAX, |visits| visits + 100);
    }

    fn idle(&self, update: Update, frame: Frame, pass: bool) -> bool {
        if frame.steady || !self.quiet {
            return false;
        }
        match update {
            Update::InView => {
                self.shown == frame.shown
                    && self.arrows == frame.arrows
                    && self.land_passes + u64::from(pass) < self.due_pass
            }
            Update::OffScreen => {
                self.shown == [false; 2] && !self.arrows && self.entities.is_empty()
            }
        }
    }

    fn differences(&self, other: &Self) -> Option<String> {
        if self.shown != other.shown {
            return Some(format!("shown {:?} against {:?}", self.shown, other.shown));
        }
        if self.arrows != other.arrows {
            return Some(format!("arrows {} against {}", self.arrows, other.arrows));
        }
        if self.entities != other.entities {
            return Some(format!(
                "entities {:?} against {:?}",
                self.entities.keys().collect::<Vec<_>>(),
                other.entities.keys().collect::<Vec<_>>()
            ));
        }
        for (name, mine, theirs) in [
            (
                "land_cursor",
                u64::from(self.land_cursor),
                u64::from(other.land_cursor),
            ),
            ("land_passes", self.land_passes, other.land_passes),
            ("due_pass", self.due_pass, other.due_pass),
        ] {
            if mine != theirs {
                return Some(format!("{name} {mine} against {theirs}"));
            }
        }
        if self.land_visits != other.land_visits {
            return Some(format!(
                "land_visits {:?} against {:?}",
                self.land_visits, other.land_visits
            ));
        }
        if self.quiet != other.quiet {
            return Some(format!("quiet {} against {}", self.quiet, other.quiet));
        }
        if self.lands != other.lands {
            return Some("lands".to_owned());
        }
        None
    }

    fn finalize_shown(&mut self, frame: Frame, budget: &Budget) {
        for kind in 0..2 {
            if budget.remaining() != 0 || !frame.shown[kind] {
                self.shown[kind] = frame.shown[kind];
            }
        }
    }

    fn create_land(
        &mut self,
        slot: Slot,
        parts: &Parts,
        was_shown: bool,
        steady: bool,
        epoch: &mut u32,
        budget: &mut Budget,
    ) -> bool {
        let changed = self.entities.get(&slot).is_none_or(|entity| {
            entity.parts.len() != parts.len()
                || parts.iter().any(|(index, target)| {
                    entity
                        .parts
                        .get(index)
                        .is_none_or(|part| part.target.mesh != target.mesh)
                })
        });
        if !changed {
            return false;
        }
        budget.charge();
        viewer_runtime::view_record::add("unit models", "history_created", 1);
        self.entities.insert(
            slot,
            Entity {
                kind: Kind::Land,
                scale: if steady || was_shown { 1.0 } else { 0.0 },
                shrinking: false,
                parts: parts
                    .iter()
                    .map(|(&index, &target)| (index, Part::new(target, epoch, steady)))
                    .collect(),
            },
        );
        true
    }

    fn leave(&mut self, steady: bool) {
        let (shown, arrows) = (self.shown, self.arrows);
        let before = self.entities.len();
        self.entities
            .retain(|slot, _| !steady && !shown[slot.0 as usize] && !arrows);
        viewer_runtime::view_record::add("unit models", "history_left_view", (before - self.entities.len()) as u64);
        self.shown = [false; 2];
        self.arrows = false;
        self.quiet = !steady && self.entities.is_empty();
    }
}

fn judge_idle(
    record: &provinces::Record,
    update: Update,
    frame: Frame,
    epoch: u32,
    budget: &Budget,
    pass: bool,
) {
    let mut eager = record.province.clone();
    let (mut spent, mut incarnation, mut queued) = (budget.clone(), epoch, 0u64);
    match update {
        Update::InView => {
            eager.visit(
                record.targets.as_ref().map(|prepared| &prepared.slots),
                std::iter::empty(),
                frame,
                &mut incarnation,
                &mut spent,
                None,
                |_, _| queued += 1,
            );
            eager.finalize_shown(frame, &spent);
        }
        Update::OffScreen => eager.leave(frame.steady),
    }
    let mut left = record.province.clone();
    if pass {
        left.land_passes += 1;
        left.step_cursor();
    }
    if let Some(difference) = left.differences(&eager) {
        let targets: Vec<_> = record
            .targets
            .as_ref()
            .map(|prepared| prepared.slots.keys().collect())
            .unwrap_or_default();
        viewer_scene_base::actor_check::differs(
            "unit walk",
            &record.id,
            &format!("{difference}; the hour holds {targets:?}"),
        );
    }
    if incarnation != epoch || queued != 0 || spent.remaining() != budget.remaining() {
        viewer_scene_base::actor_check::differs(
            "unit walk",
            &record.id,
            &format!(
                "the visit would have spent something: incarnation {incarnation} against \
                 {epoch}, {queued} queued, allowance {} against {}",
                spent.remaining(),
                budget.remaining()
            ),
        );
    }
}

#[derive(Default)]
struct WalkCounts {
    updates: u64,
    in_view: u64,
    off_screen: u64,
    visited: u64,
    empty: u64,
    lands: u64,
    entities: u64,
    candidates: u64,
    idle: u64,
    unchanged: u64,
    counters_only: u64,
    changed: u64,
}

impl WalkCounts {
    fn record(&self) {
        use viewer_runtime::view_record::add;
        for (name, value) in [
            ("updates", self.updates),
            ("in_view", self.in_view),
            ("off_screen", self.off_screen),
            ("visited", self.visited),
            ("empty", self.empty),
            ("lands", self.lands),
            ("entities", self.entities),
            ("candidates", self.candidates),
            ("idle", self.idle),
            ("visits_unchanged", self.unchanged),
            ("visits_counters_only", self.counters_only),
            ("visits_changed", self.changed),
        ] {
            add("unit walk", name, value);
        }
    }

    fn judge(&mut self, before: &Province, after: &Province) {
        if before == after {
            self.unchanged += 1;
            return;
        }
        let mut counted = after.clone();
        counted.land_visits.clone_from(&before.land_visits);
        counted.land_cursor = before.land_cursor;
        if counted == *before {
            self.counters_only += 1;
        } else {
            self.changed += 1;
        }
    }
}

pub struct FrameModels {
    pub units: viewer_models::Moving,
    pub buildings: Option<Vec<(usize, ModelInstance)>>,
}

#[derive(Default)]
pub struct History {
    targets: Targets,
    movement: Vec<(Slot, MovementDelta)>,
    standing: Vec<(usize, ModelInstance)>,
    standing_next: Vec<(usize, ModelInstance)>,
    standing_owed: bool,
    moving: Vec<(usize, MovementDelta)>,
    was_moving: Vec<usize>,
    movement_delta: Option<f32>,
    scale_delta: Option<f32>,
    building_time: Option<f32>,
    naval: naval::History,
    combats: naval_combat::History,
    provinces: Provinces,
    updates: Vec<(u32, Update)>,
    queued: Vec<(u32, Slot, bool)>,
    province_bounds: Vec<(u32, Option<[f32; 4]>)>,
    province_boxes: u64,
    bounds_ptr: usize,
    bounds: Arc<BTreeMap<u32, [f32; 4]>>,
    last: Option<f32>,
    drawn_at: BTreeMap<Slot, ([f32; 3], u32, Option<[f32; 3]>)>,
    schedule: Shared,
    epoch: u32,
    steady: bool,
    whole: bool,
    checks: u64,
    held_slots: usize,
    held_walks: u32,
    scaling_figures: bool,
    unbudgeted: bool,
    raids: Vec<(usize, ModelInstance)>,
    raid_epoch: u32,
    land_stamp: u64,
    fixed_province_cursor: u32,
    any_shown: bool,
}

#[derive(Clone, Copy, Debug)]
struct MovementDelta {
    base: [f32; 3],
    at: [f32; 3],
    turn: f32,
    scale: f32,
}

impl MovementDelta {
    fn new(position: &Position, at: AtHead, rotation: f32, scale: f32) -> Self {
        Self {
            base: position.at(),
            at: at.at,
            turn: at.heading.map_or(0.0, |heading| {
                heading + MESH_FORWARD_OFFSET - rotation
            }),
            scale: at
                .scale
                .map_or(1.0, |drawn| if scale > 0.0 { drawn / scale } else { 1.0 }),
        }
    }

    fn apply(self, mut instance: ModelInstance) -> ModelInstance {
        let (sin, cos) = self.turn.sin_cos();
        let [x, y, z] =
            std::array::from_fn(|axis| (instance.position[axis] - self.base[axis]) * self.scale);
        instance.position = [
            self.at[0] + x * cos - z * sin,
            self.at[1] + y,
            self.at[2] + x * sin + z * cos,
        ];
        instance.rotation += self.turn;
        instance.scale *= self.scale;
        instance
    }
}

impl History {
    pub fn land_stamp(&self) -> u64 {
        self.land_stamp
    }

    fn land_changed(&mut self) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        self.land_stamp = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn set_selection(&mut self, selected: &BTreeSet<Unit>) {
        self.naval.set_selection(selected);
    }

    pub fn set_movement<'a>(
        &mut self,
        positions: impl Iterator<Item = (Unit, &'a Position, f32, f32)>,
        history: &SharedMovement,
    ) {
        self.land_changed();
        self.movement.clear();
        let mut history = history.lock().unwrap_or_else(|error| error.into_inner());
        self.movement_delta = history.delta();
        for (unit, position, rotation, scale) in positions {
            let slot = match unit {
                Unit::Division(id) => (Kind::Land, id),
                Unit::TaskForce(id) => (Kind::Ship, id),
                Unit::RailwayGun(_) => continue,
            };
            if let Some(at) = history.at_head(unit, position) {
                self.movement
                    .push((slot, MovementDelta::new(position, at, rotation, scale)));
            }
        }
        self.movement.sort_unstable_by_key(|entry| entry.0);
        self.movement.dedup_by_key(|entry| entry.0);
    }

    pub fn prepare_arrow_bounds(
        &mut self,
        map: &content_reader_map::map::MapData,
        known: &Arc<BTreeMap<u32, [f32; 4]>>,
    ) {
        if !self.bounds.is_empty() {
            return;
        }
        self.land_changed();
        self.bounds = if known.is_empty() {
            Arc::new(province_boxes(&ProvinceMap {
                width: map.width,
                height: map.height,
                ids: &map.province_ids,
            }))
        } else {
            Arc::clone(known)
        };
        self.provinces.ensure(self.bounds.keys().copied());
        self.provinces.prepare_inputs(&self.targets, &self.naval);
        self.prepare_province_bounds();
    }

    fn prepare_province_bounds(&mut self) {
        self.bounds_ptr = Arc::as_ptr(&self.bounds) as usize;
        self.province_boxes += 1;
        self.province_bounds.clear();
        self.province_bounds.extend(
            self.provinces
                .keys()
                .map(|&id| (id, self.bounds.get(&id).copied())),
        );
    }

    pub fn select_provinces(&mut self, provinces: BTreeSet<u32>) {
        self.schedule
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .set_selected(provinces);
    }

    pub fn arrows_admitted(&self, province: u32) -> bool {
        self.provinces
            .get(&province)
            .is_some_and(|province| province.arrows)
    }
    pub fn set_naval(&mut self, sources: NavalSources) {
        self.land_changed();
        let changed = self
            .provinces
            .ensure(sources.candidates.iter().map(|candidate| candidate.province));
        self.naval.install(sources);
        {
            let _join_span = viewer_gpu::profiling::span("units_join_naval");
            self.provinces.prepare_inputs(&self.targets, &self.naval);
        }
        if changed {
            self.prepare_province_bounds();
        }
    }
    pub fn set(
        &mut self,
        targets: Vec<Target>,
        bounds: Arc<BTreeMap<u32, [f32; 4]>>,
        steady: bool,
    ) {
        self.set_prepared(targets.into(), bounds, steady);
    }

    pub fn set_prepared(
        &mut self,
        targets: Targets,
        bounds: Arc<BTreeMap<u32, [f32; 4]>>,
        steady: bool,
    ) {
        self.set_prepared_join(targets, bounds, steady, true);
    }

    pub fn set_prepared_with_naval(
        &mut self,
        targets: Targets,
        bounds: Arc<BTreeMap<u32, [f32; 4]>>,
        steady: bool,
        sources: NavalSources,
    ) {
        self.set_prepared_join(targets, bounds, steady, false);
        self.set_naval(sources);
    }

    fn set_prepared_join(
        &mut self,
        targets: Targets,
        bounds: Arc<BTreeMap<u32, [f32; 4]>>,
        steady: bool,
        join: bool,
    ) {
        self.land_changed();
        let mut changed = false;
        if !bounds.is_empty() && !Arc::ptr_eq(&self.bounds, &bounds) {
            self.provinces.ensure(bounds.keys().copied());
            self.bounds = bounds;
            changed = true;
        }
        changed |= self.provinces.install_targets(&self.targets, &targets);
        self.targets = targets;
        if join {
            let _join_span = viewer_gpu::profiling::span("units_join_prepared");
            self.provinces.prepare_inputs(&self.targets, &self.naval);
        }
        self.steady = steady;
        if changed {
            self.prepare_province_bounds();
        }
    }

    pub fn set_raids(&mut self, raids: Vec<(usize, ModelInstance)>) {
        if self.raid_epoch == 0 {
            self.epoch += 1;
            self.raid_epoch = self.epoch;
        }
        self.raids = raids;
    }

    pub fn settle(&mut self) {
        self.steady = true;
    }

    pub fn stand_whole(&mut self, whole: bool) {
        self.whole = whole;
    }

    pub fn set_transition_step(&mut self, scale_delta: Option<f32>, building_time: Option<f32>) {
        self.scale_delta = scale_delta;
        self.building_time = building_time;
    }

    pub fn field_replaced(&mut self) {
        self.standing_owed = true;
    }

    pub fn restart_live(&mut self) {
        self.reset(None);
        self.last = None;
        self.steady = false;
    }

    pub fn reset(&mut self, provinces: Option<&BTreeSet<u32>>) {
        self.land_changed();
        (self.held_slots, self.held_walks, self.unbudgeted) = (0, 0, true);
        self.fixed_province_cursor = 0;
        if provinces.is_none() {
            self.scaling_figures = false;
            self.any_shown = false;
        }
        self.naval.reset(provinces);
        self.combats.reset(provinces);
        self.schedule
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .reset(provinces);
        if provinces.is_none() && self.raid_epoch != 0 {
            self.epoch += 1;
            self.raid_epoch = self.epoch;
        }
        self.provinces.reset(provinces);
    }

    pub fn share_schedule(&mut self, schedule: &Shared) {
        if !Arc::ptr_eq(&self.schedule, schedule) {
            self.schedule = Arc::clone(schedule);
        }
    }

    pub fn advance_schedule(&mut self, camera: Camera, viewport: [u32; 2]) {
        let mut schedule = self
            .schedule
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        schedule.advance_frame_boxes(&self.province_bounds, camera, viewport, self.steady, self.province_boxes);
    }

    pub fn schedule(&self) -> &Shared {
        &self.schedule
    }

    pub fn carrying_figures(&self) -> bool {
        self.held_slots != 0
    }

    pub fn scaling_figures(&self) -> bool {
        self.scaling_figures
    }

    pub fn take_province_frame(&self, time: f32) -> Option<(ProvinceFrame, FrameRestore)> {
        if self.last.is_some_and(|previous| time < previous) {
            return None;
        }
        self.schedule
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take_frame()
    }

    pub fn untake_province_frame(&self, restore: FrameRestore) {
        self.schedule
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .untake_frame(restore);
    }


    fn floor(&self) -> usize {
        match viewer_runtime::frame_budget::BOUND.saturating_sub(self.held_walks) {
            0 => usize::MAX,
            left => self.held_slots.div_ceil(left as usize),
        }
    }

    fn carried(&mut self, held: usize) {
        self.held_slots = held;
        self.held_walks = if held == 0 { 0 } else { self.held_walks + 1 };
    }

    #[expect(clippy::too_many_arguments, reason = "the camera and viewport, the time and gates, the limit, the building frame and the province frame")]
    pub fn update_models_with_frame<B: Interleaved<Placed = (usize, ModelInstance)>>(
        &mut self,
        camera: Camera,
        viewport: [u32; 2],
        time: f32,
        gates: Gates,
        limit: i32,
        buildings: impl FnOnce(f32, bool) -> B,
        frame: Option<&ProvinceFrame>,
    ) -> FrameModels {
        let _update_span = viewer_gpu::profiling::span("step_update_models");
        if self.bounds_ptr != Arc::as_ptr(&self.bounds) as usize {
            self.prepare_province_bounds();
        }
        let building_time = self.building_time.take().unwrap_or(time);
        let mut buildings = buildings(building_time, self.steady);
        use viewer_runtime::frame_budget;
        let admission = frame_budget::actors_admission();
        if matches!(admission, Some(frame_budget::ActorsAdmission::Deadline(_)))
            && let (Some(spent), Some(room)) = (frame_budget::spent(), frame_budget::room(frame_budget::Mark::Actors))
        {
            viewer_runtime::view_record::add("unit models", "budget_spent_us", spent.as_micros() as u64);
            viewer_runtime::view_record::add("unit models", "budget_room_us", room.as_micros() as u64);
        }
        let mut budget = Budget::new(limit, self.steady || self.whole);
        let land_shown = gates.units(camera.height);
        let ship_shown = gates.ships(camera.height);
        let arrows_shown = camera.height < gates.arrows;
        let placed = if !self.any_shown
            && !land_shown
            && !ship_shown
            && !arrows_shown
            && self.provinces.populated.is_empty()
            && self.combats.is_empty()
            && self.raids.is_empty()
            && self.standing.is_empty()
            && self.was_moving.is_empty()
            && viewer_scene_base::actor_check::every().is_none()
        {
            if self.last.is_some_and(|previous| time < previous) {
                self.reset(None);
            }
            self.last = Some(time);
            self.scale_delta = None;
            self.movement_delta = None;
            self.scaling_figures = false;
            let standing = std::mem::take(&mut self.standing_owed).then(Vec::new);
            viewer_models::Moving {
                standing,
                moved: Vec::new(),
            }
        } else {
            if land_shown || ship_shown {
                self.any_shown = true;
            }
            let placed = self.step_with_frame(
                time,
                gates,
                [land_shown, ship_shown],
                arrows_shown,
                |schedule, _, bounds, steady, boxes| {
                    schedule.advance_frame_boxes(bounds, camera, viewport, steady, boxes);
                },
                &mut budget,
                |id, budget| buildings.through(id, budget),
                frame,
                admission,
            );
            if !land_shown
                && !ship_shown
                && !arrows_shown
                && self.provinces.populated.is_empty()
                && self.combats.is_empty()
                && self.standing.is_empty()
                && self.was_moving.is_empty()
            {
                self.any_shown = false;
            }
            placed
        };
        let models = FrameModels {
            units: placed,
            buildings: buildings.finish(&mut budget),
        };
        self.carried(budget.held());
        viewer_runtime::view_record::add("unit models", "history_held", self.held_slots as u64);
        match admission {
            None => frame_budget::check::quiet("unit figures", self.held_slots),
            Some(_) => frame_budget::check::carrying("unit figures", self.held_slots, self.held_walks),
        }
        models
    }




    #[expect(clippy::too_many_arguments, reason = "the time and gates, what is shown and in view, the budget, the building step, the province frame and admission")]
    fn step_with_frame(
        &mut self,
        time: f32,
        gates: Gates,
        shown: [bool; 2],
        arrows: bool,
        advance_schedule: impl FnOnce(
            &mut viewer_gpu::province_schedule::Schedule,
            &Provinces,
            &[(u32, Option<[f32; 4]>)],
            bool,
            u64,
        ),
        budget: &mut Budget,
        mut buildings: impl FnMut(u32, &mut Budget),
        province_frame: Option<&ProvinceFrame>,
        admission: Option<viewer_runtime::frame_budget::ActorsAdmission>,
    ) -> viewer_models::Moving {
        self.land_changed();
        let (deadline, mut fixed_cap) = match admission {
            Some(viewer_runtime::frame_budget::ActorsAdmission::Deadline(deadline)) => {
                (Some(deadline).filter(|_| !std::mem::take(&mut self.unbudgeted)), None)
            }
            Some(viewer_runtime::frame_budget::ActorsAdmission::Fixed { limit }) => {
                self.unbudgeted = false;
                budget.set_floor(0);
                (None, Some(CandidateCap::new(limit)))
            }
            None => (None, None),
        };
        if deadline.is_some() {
            budget.set_floor(self.floor());
        }
        if self.last.is_some_and(|previous| time < previous) {
            self.reset(None);
        }
        let delta = self.last.map_or(0.0, |previous| (time - previous).max(0.0));
        let scale_delta = match (self.last, self.scale_delta.take()) {
            (Some(_), Some(scale_delta)) => scale_delta,
            _ => delta,
        };
        let frame = Frame {
            delta,
            scale_delta,
            gates,
            shown,
            arrows,
            steady: self.steady,
            whole: self.steady || self.whole,
        };
        self.last = Some(time);
        let animators = Frame {
            delta: self.movement_delta.take().unwrap_or(frame.delta),
            ..frame
        };
        self.combats.begin_frame(frame.delta);
        let schedule_span = viewer_gpu::profiling::span("units_schedule");
        self.queued.clear();
        self.updates.clear();
        match province_frame {
            Some(taken) => {
                self.updates.extend(taken.updates_iter());
                self.updates.sort_unstable_by_key(|&(id, _)| id);
            }
            None => {
                let schedule = Arc::clone(&self.schedule);
                let mut schedule = schedule
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if !schedule.take_pending() {
                    advance_schedule(
                        &mut schedule,
                        &self.provinces,
                        &self.province_bounds,
                        self.steady,
                        self.province_boxes,
                    );
                    schedule.take_pending();
                }
                self.updates.extend(schedule.updates());
                self.updates.sort_unstable_by_key(|&(id, _)| id);
            }
        }
        drop(schedule_span);
        let provinces_span = viewer_gpu::profiling::span("units_provinces");
        let mut counts = WalkCounts::default();
        let judged = viewer_scene_base::actor_check::due(&mut self.checks);
        let mut judged_before = Vec::new();
        let land_pass = frame.shown[Kind::Land as usize];
        let dense = &mut self.provinces;
        let mut scaling_figures = false;
        let mut next_cursor: Option<u32> = None;
        let pivot = if fixed_cap.is_some() && self.fixed_province_cursor != 0 {
            self.updates.partition_point(|&(id, _)| id < self.fixed_province_cursor)
        } else {
            0
        };
        let slices: [&[(u32, Update)]; 2] = if pivot == 0 {
            [self.updates.as_slice(), &[]]
        } else {
            [&self.updates[pivot..], &self.updates[..pivot]]
        };
        for slice in slices {
            let mut at = 0;
            for &(id, update) in slice {
                while at < dense.records.len() && dense.records[at].id < id {
                    at += 1;
                }
                let Some(record) = dense.records.get_mut(at).filter(|record| record.id == id) else {
                    continue;
                };
                counts.updates += 1;
                let pass = land_pass && budget.remaining() != 0;
                if record.province.idle(update, frame, pass)
                    && !record.has_candidates
                    && record.applied_hour()
                    && !self.combats.holds(id)
                {
                    counts.idle += 1;
                    if judged {
                        judge_idle(record, update, frame, self.epoch, budget, pass);
                    }
                    if pass {
                        record.province.land_passes += 1;
                        record.province.step_cursor();
                    }
                    continue;
                }
                if judged {
                    judged_before.push((at, record.province.clone()));
                }
                let province = &mut record.province;
                buildings(id, budget);
                match update {
                    Update::InView => {
                        counts.in_view += 1;
                        counts.lands += province.lands.len() as u64;
                        counts.entities += province.entities.len() as u64;
                        counts.candidates += u64::from(record.has_candidates);
                        let land_was_shown = province.shown[Kind::Land as usize];
                        let targets = record.targets.as_ref().map(|p| &p.slots);
                        counts.visited += 1;
                        counts.empty += u64::from(
                            province.entities.is_empty() && targets.is_none_or(BTreeMap::is_empty),
                        );
                        let (formations, combat) = self.naval.representatives(id, animators);
                        let queued_before = self.queued.len();
                        let was_exhausted = fixed_cap.as_ref().is_some_and(|cap| cap.exhausted);
                        province.visit(
                            targets,
                            formations,
                            frame,
                            &mut self.epoch,
                            budget,
                            fixed_cap.as_mut(),
                            |slot, shown| self.queued.push((id, slot, shown)),
                        );
                        if !was_exhausted
                            && fixed_cap.as_ref().is_some_and(|cap| cap.exhausted)
                        {
                            next_cursor.get_or_insert(id);
                        }
                        self.combats.visit(
                            id,
                            self.naval.combat(id, combat),
                            frame,
                            land_was_shown,
                            &mut self.epoch,
                            budget,
                        );
                        province.finalize_shown(frame, budget);
                        scaling_figures |= province
                            .entities
                            .values()
                            .any(|entity| entity.scaling(frame));
                        if let Some(deadline) = deadline
                            && !budget.is_cut()
                            && self.queued.len() > queued_before
                            && std::time::Instant::now() >= deadline
                        {
                            budget.cut();
                        }
                    }
                    Update::OffScreen => {
                        counts.off_screen += 1;
                        self.combats
                            .leave(id, province.shown[Kind::Land as usize], self.steady);
                        province.leave(self.steady);
                    }
                }
                if province.entities.is_empty() {
                    dense.populated.remove(&at);
                } else {
                    dense.populated.insert(at);
                }
                let record = &mut dense.records[at];
                record.applied.clone_from(&record.targets);
            }
        }
        if fixed_cap.is_some() {
            self.fixed_province_cursor = next_cursor.unwrap_or(0);
        }
        drop(provinces_span);
        buildings(u32::MAX, budget);
        let deferred_span = viewer_gpu::profiling::span("units_deferred");
        for (id, slot, shown) in self.queued.drain(..) {
            let dense = &mut self.provinces;
            let at = dense.indices[&id];
            let record = &mut dense.records[at];
            let created = record.province.create_land(
                slot,
                &record.targets.as_ref().unwrap().slots[&slot],
                shown || frame.whole,
                self.steady,
                &mut self.epoch,
                budget,
            );
            if created
                && let Some(cap) = fixed_cap.as_mut()
            {
                cap.completed += 1;
            }
            if !record.province.entities.is_empty() {
                dense.populated.insert(at);
            }
            record.province.quiet &= record
                .province
                .entities
                .values()
                .all(|entity| entity.scale >= 1.0 && !entity.shrinking);
            scaling_figures |= record
                .province
                .entities
                .values()
                .any(|entity| entity.scaling(frame));
        }
        drop(deferred_span);
        if let Some(cap) = fixed_cap {
            viewer_runtime::frame_budget::record_actor_turn(cap.stats());
        }
        self.scaling_figures = scaling_figures;
        if judged {
            for (at, before) in &judged_before {
                counts.judge(before, &self.provinces.records[*at].province);
            }
            viewer_scene_base::actor_check::checked("unit walk", counts.updates);
        }
        counts.record();
        self.combats.advance(frame.delta);
        let raid_epoch = self.raid_epoch;
        let _collect_span = viewer_gpu::profiling::span("units_collect");
        let mut next = std::mem::take(&mut self.standing_next);
        let mut moving = std::mem::take(&mut self.moving);
        next.clear();
        moving.clear();
        self.provinces.standing(&mut next, &mut moving, &self.movement);
        next.extend(self.combats.placed());
        next.extend(self.raids.iter().map(|&(mesh, instance)| {
            (
                mesh,
                ModelInstance {
                    animation_epoch: raid_epoch,
                    ..instance
                },
            )
        }));
        let kept = !std::mem::take(&mut self.standing_owed)
            && next.len() == self.standing.len()
            && std::iter::zip(&next, &self.standing).all(|(now, held)| {
                now.0 == held.0 && bytemuck::bytes_of(&now.1) == bytemuck::bytes_of(&held.1)
            });
        std::mem::swap(&mut self.standing, &mut next);
        self.standing_next = next;
        let mut moved: Vec<(usize, ModelInstance)> = moving
            .iter()
            .map(|&(ordinal, delta)| (ordinal, delta.apply(self.standing[ordinal].1)))
            .collect();
        if kept {
            moved.extend(self.was_moving.iter().copied().filter_map(|ordinal| {
                moving
                    .binary_search_by_key(&ordinal, |entry| entry.0)
                    .is_err()
                    .then(|| (ordinal, self.standing[ordinal].1))
            }));
            moved.sort_unstable_by_key(|entry| entry.0);
        }
        self.was_moving.clear();
        self.was_moving
            .extend(moving.iter().map(|&(ordinal, _)| ordinal));
        self.moving = moving;
        if viewer_runtime::view_record::on() {
            use viewer_runtime::view_record::add;
            add("unit walk", "standing", self.standing.len() as u64);
            add("unit walk", "standing_kept", u64::from(kept));
            add("unit walk", "moved_parts", moved.len() as u64);
            self.note_motion();
        }
        viewer_models::Moving {
            standing: (!kept).then(|| self.standing.clone()),
            moved,
        }
    }

    fn note_motion(&mut self) {
        use viewer_runtime::view_record::{add, set};
        let distance = |a: [f32; 3], b: [f32; 3]| (a[0] - b[0]).hypot(a[2] - b[2]);
        let mut now = BTreeMap::new();
        for at in self.provinces.populated.iter() {
            for (slot, entity) in &self.provinces.records[at].province.entities {
                let Some(part) = entity.parts.values().next().filter(|_| slot.0 == Kind::Land) else { continue };
                let delta = self.movement.binary_search_by_key(slot, |entry| entry.0).ok().map(|index| self.movement[index].1);
                let root = delta.map_or(part.target.instance, |delta| delta.apply(part.target.instance)).position;
                now.insert(*slot, (root, part.identity, delta.map(|delta| delta.at)));
            }
        }
        let (mut jumps, mut restarts, mut appeared) = (0, 0, 0);
        for (slot, &(root, identity, drawn)) in &now {
            let Some(&(was, was_identity, was_drawn)) = self.drawn_at.get(slot) else {
                appeared += 1;
                continue;
            };
            let allowed = drawn.zip(was_drawn).map_or(0.0, |(drawn, was)| distance(drawn, was));
            if distance(root, was) > allowed + MOTION_SLACK {
                jumps += 1;
            }
            restarts += u64::from(identity != was_identity);
        }
        add("units", "jumps", jumps);
        add("units", "restarts", restarts);
        add("units", "appeared", appeared);
        set("units", "figures", now.len() as u64);
        self.drawn_at = now;
    }

    pub fn has_land_figures(&self) -> bool {
        for at in self.provinces.populated.iter() {
            let record = &self.provinces.records[at];
            for (slot, entity) in &record.province.entities {
                if slot.0 == Kind::Land && !entity.shrinking && entity.placed().next().is_some() {
                    return true;
                }
            }
        }
        false
    }

    pub fn land_figures(&self) -> Vec<LandFigure> {
        let mut figures = Vec::new();
        for at in self.provinces.populated.iter() {
            let record = &self.provinces.records[at];
            for (slot, entity) in &record.province.entities {
                if slot.0 != Kind::Land || entity.shrinking {
                    continue;
                }
                let delta = self
                    .movement
                    .binary_search_by_key(slot, |entry| entry.0)
                    .ok()
                    .map(|index| self.movement[index].1);
                let order = entity.parts.values().next().map_or(0, |part| part.target.order);
                figures.extend(entity.placed().map(|(mesh, instance)| LandFigure {
                    province: record.id,
                    order,
                    mesh,
                    instance: delta.map_or(instance, |delta| delta.apply(instance)),
                }));
            }
        }
        figures
    }

    pub fn combat_warnings(&self) -> Vec<String> {
        self.combats.warnings()
    }

    pub fn combat_clocks(
        &self,
    ) -> BTreeMap<(usize, u32, u32), viewer_models::entity_animation::Clock> {
        self.combats.clocks()
    }
}



use std::sync::Arc;

use content_reader_mesh::mesh::{NavalHitMissEffect, Transform};
use viewer_models::{
    entity_animation::{self, Clock, Event, Player, Rig},
    mesh_pose::{self, Actor, Binding, LookupMode, Matrix},
    ModelInstance,
    PaletteJoint,
};

pub struct Info {
    pub rig: Arc<Rig>,
    pub palette: Arc<Vec<PaletteJoint>>,
    timings: Result<Vec<NavalHitMissEffect>, String>,
    locators: [Result<Vec<String>, String>; 2],
}

impl Info {
    pub fn new(rig: Arc<Rig>, palette: Arc<Vec<PaletteJoint>>, normal_state: &str) -> Self {
        let timings = rig.nodes.first().map_or_else(
            || Err("naval impact hull has no root actor".to_owned()),
            |root| {
                root.clips
                    .iter()
                    .find(|clip| state_hash(&clip.state.name) == state_hash(normal_state))
                    .map_or_else(
                        || Ok(Vec::new()),
                        |clip| match &clip.state.naval_hitmiss_error {
                            Some(reason) => Err(reason.clone()),
                            None => Ok(clip.state.naval_hitmiss_effects.clone()),
                        },
                    )
            },
        );
        let locators = ["hit_effect_locator", "miss_effect_locator"]
            .map(|prefix| contiguous_locators(&rig, prefix));
        Self {
            rig,
            palette,
            timings,
            locators,
        }
    }
}

pub struct Tracker {
    info: Arc<Info>,
    player: Player,
    palette: Vec<PaletteJoint>,
    actors: Arc<[Actor]>,
    events: Vec<Event>,
    previous: f64,
}

impl Tracker {
    pub fn new(info: Arc<Info>) -> Self {
        Self {
            player: Player::new(&info.rig),
            palette: (*info.palette).clone(),
            info,
            actors: Arc::from([]),
            events: Vec::new(),
            previous: 0.0,
        }
    }

    pub fn advance_hidden(&mut self, clock: &Clock) {
        self.player.advance_hidden(&self.info.rig, clock);
    }

    pub fn sample(&mut self, instance: ModelInstance, clock: &Clock) {
        self.events.clear();
        self.player.evaluate_clock(
            &self.info.rig,
            instance,
            clock,
            &mut self.palette,
            &mut self.events,
        );
        self.actors = mesh_pose::actors(&self.info.rig, Some(&self.player), false);
    }

    pub fn probe(&mut self, clock: &Clock) -> Result<usize, String> {
        self.advance_hidden(clock);
        self.actors = mesh_pose::actors(&self.info.rig, Some(&self.player), false);
        let current = self.player.root_clip_phase(&self.info.rig);
        let previous = std::mem::replace(&mut self.previous, current);
        self.info
            .timings
            .as_ref()
            .map(|timings| crossings(timings, previous, current))
            .map_err(Clone::clone)
    }

    pub fn locator(&self, instance: ModelInstance, name: &str) -> Result<Matrix, String> {
        locator_matrix(
            &self.info.rig,
            &self.actors,
            instance,
            name,
            LookupMode::Naval,
        )?
        .ok_or_else(|| format!("naval impact locator {name:?} is unavailable"))
    }
}

pub struct TargetView<'a> {
    pub status: u8,
    pub instance: ModelInstance,
    pub tracker: &'a Tracker,
}

pub fn choose(
    targets: &[TargetView<'_>],
    effects: &[Vec<Option<(usize, u32)>>; 4],
    root_scale: f32,
    random: &mut impl FnMut() -> u32,
) -> Result<Option<(usize, ModelInstance)>, String> {
    let count = targets.iter().filter(|target| target.status != 3).count();
    let Some(index) = target_index(count, random) else {
        return Ok(None);
    };
    let target = targets
        .iter()
        .filter(|target| target.status != 3)
        .nth(index)
        .unwrap();
    let sample = (random() & 0x7fff_ffff) as f32 / 2_147_483_648.0;
    let branch = usize::from(sample < 0.5);
    let locators = target.tracker.info.locators[branch]
        .as_ref()
        .map_err(Clone::clone)?;
    if locators.is_empty() {
        return Ok(None);
    }
    let locator = &locators[(random() & 0x7fff_ffff) as usize % locators.len()];
    let effects = &effects[branch * 2];
    if effects.is_empty() {
        return Err(format!(
            "naval impact {}-big effect list is empty",
            if branch == 0 { "hit" } else { "miss" }
        ));
    }
    let effect = (random() & 0x7fff_ffff) as usize % effects.len();
    let (mesh, animation) = effects[effect].ok_or_else(|| {
        format!(
            "naval impact {}-big effect entry {effect} is unavailable",
            if branch == 0 { "hit" } else { "miss" }
        )
    })?;
    let matrix = target.tracker.locator(target.instance, locator)?;
    Ok(Some((mesh, effect_instance(matrix, root_scale, animation))))
}

pub fn expired(now: f64, birth: f64, death_time: f32) -> bool {
    f64::from(death_time) < now - birth
}

fn crossings(timings: &[NavalHitMissEffect], previous: f64, current: f64) -> usize {
    timings
        .iter()
        .filter(|event| previous < f64::from(event.time) && f64::from(event.time) <= current)
        .count()
}

fn state_hash(name: &str) -> u32 {
    name.bytes()
        .take_while(|byte| *byte != 0)
        .fold(0x811c_9dc5, |hash, byte| {
            (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
        })
}

fn target_index(count: usize, random: &mut impl FnMut() -> u32) -> Option<usize> {
    (count != 0).then(|| {
        ((random() & 0x7fff_ffff) as usize % (count + 2)).min(count - 1)
    })
}

fn contiguous_locators(rig: &Rig, prefix: &str) -> Result<Vec<String>, String> {
    let source = rig
        .nodes
        .first()
        .and_then(|root| root.native.as_ref())
        .ok_or("naval impact hull has no native root source")?;
    let mut names = Vec::new();
    for number in 1.. {
        let name = format!("{prefix}{number}");
        if mesh_pose::lookup(source, &name, LookupMode::Naval).is_none() {
            break;
        }
        names.push(name);
    }
    Ok(names)
}

pub(super) fn locator_matrix(
    rig: &Rig,
    actors: &[Actor],
    instance: ModelInstance,
    name: &str,
    mode: LookupMode,
) -> Result<Option<Matrix>, String> {
    let source = rig
        .nodes
        .first()
        .and_then(|root| root.native.as_ref())
        .ok_or("naval combat actor has no native root source")?;
    let Some(binding) = mesh_pose::lookup(source, name, mode) else {
        return Ok(None);
    };
    let actor = actors
        .first()
        .ok_or("naval combat actor has no evaluated native actor")?;
    let local = match binding {
        Binding::Locator(locator) if locator.parent.is_none() => binding.local(Ok(None))?,
        _ => binding.local(
            actor
                .pose
                .as_ref()
                .map(|pose| Some(pose.joints.as_slice()))
                .map_err(Clone::clone),
        )?,
    };
    Ok(Some(mesh_pose::multiply(
        matrix(entity_animation::world_transform(instance)),
        mesh_pose::multiply(*actor.world.as_ref().map_err(Clone::clone)?, local),
    )))
}

fn matrix(transform: Transform) -> Matrix {
    [
        [
            transform.basis[0][0],
            transform.basis[0][1],
            transform.basis[0][2],
            0.0,
        ],
        [
            transform.basis[1][0],
            transform.basis[1][1],
            transform.basis[1][2],
            0.0,
        ],
        [
            transform.basis[2][0],
            transform.basis[2][1],
            transform.basis[2][2],
            0.0,
        ],
        [
            transform.translation[0],
            transform.translation[1],
            transform.translation[2],
            1.0,
        ],
    ]
}

fn effect_instance(matrix: Matrix, root_scale: f32, animation: u32) -> ModelInstance {
    ModelInstance {
        position: matrix[3][..3].try_into().unwrap(),
        scale: 1.0,
        native_flags: 4,
        native_basis: std::array::from_fn(|axis| {
            std::array::from_fn(|component| matrix[axis][component] * root_scale)
        }),
        animation,
        ..ModelInstance::default()
    }
}

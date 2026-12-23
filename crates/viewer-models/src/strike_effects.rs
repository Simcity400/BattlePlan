use super::entity_animation::{self, Clock, Request};
use crate::{ModelInstance, ModelLibrary, WATER_HEIGHT};
use replay_data::rows::tables;
use replay_frame::frame::DecodedFrame;
use std::{collections::BTreeMap, io, sync::Arc};
use viewer_gpu::{camera::Camera, province_admission::Admission};
use dashboard_tables::table_access::{Available, rows};

pub(crate) const NUCLEAR_ENTITY: &str = "nuke_entity";
pub(crate) const THERMONUCLEAR_ENTITY: &str = "nuke_big_entity";
pub(crate) const THERMONUCLEAR_TYPE: u32 = 1;
pub(crate) const CRITICAL_BOMBARDMENT_ENTITY: &str = "missile_explosion_entity_small";
pub(crate) const MISSILE_EXPLOSION_ENTITY: &str = "missile_explosion_entity";
pub(crate) const IMPACT_STATE: &str = "attack";
const SEED: u32 = 0x4e55_4b45;
const BOMBARDMENT_SEED: u32 = 0x4352_4954;
const MISSILE_SEED: u32 = 0x4d49_5353;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Effect {
    Nuclear = 0,
    Thermonuclear = 1,
    CriticalBombardment = 2,
    MissileExplosion = 3,
}

pub type Clocks = BTreeMap<(usize, u32, u32), Clock>;

#[derive(Clone, Debug, PartialEq)]
pub struct Impact {
    pub id: u64,
    pub province: u32,
    pub effect: Effect,
    pub position: [f32; 3],
    pub bounds: [f32; 4],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Impacts {
    pub impacts: Vec<Impact>,
    pub refused: Vec<String>,
}

impl Impacts {
    pub fn read(
        frame: &DecodedFrame,
        province: impl Fn(u32) -> Option<([f32; 3], [f32; 4])>,
    ) -> io::Result<Self> {
        let available = rows::<tables::NuclearStrikes>(frame)?;
        let refused = match &available {
            Available::Complete(_) => None,
            Available::Truncated { missing, .. } => Some(truncated(*missing)),
            Available::Unavailable { reason } => Some(unavailable(reason)),
            Available::NotRecorded { mode } => Some(format!(
                "NuclearStrikes not recorded in a {mode} recording: impacts have no effect"
            )),
        };
        let mut out = Self {
            impacts: Vec::new(),
            refused: refused.into_iter().collect(),
        };
        let unplaced = available
            .rows()
            .iter()
            .filter(|row| !out.locate(row.id, row.province, row.nuke_type, &province))
            .count();
        out.refused.extend(unplaced_refusal(unplaced));
        Ok(out)
    }

    pub fn locate(
        &mut self,
        id: u64,
        province: u32,
        nuke_type: u32,
        place: impl Fn(u32) -> Option<([f32; 3], [f32; 4])>,
    ) -> bool {
        let Some(impact) = impact(id, province, nuke_type, place) else {
            return false;
        };
        self.impacts.push(impact);
        true
    }
}

pub fn impact(
    id: u64,
    province: u32,
    nuke_type: u32,
    place: impl Fn(u32) -> Option<([f32; 3], [f32; 4])>,
) -> Option<Impact> {
    let (position, bounds) = place(province)?;
    Some(Impact {
        id,
        province,
        effect: if nuke_type == THERMONUCLEAR_TYPE {
            Effect::Thermonuclear
        } else {
            Effect::Nuclear
        },
        position,
        bounds,
    })
}

pub fn truncated(missing: u32) -> String {
    format!("NuclearStrikes truncated: {missing} impacts have no effect")
}

pub fn unavailable(reason: impl std::fmt::Display) -> String {
    format!("NuclearStrikes unavailable ({reason}): impacts have no effect")
}

pub fn unplaced_refusal(unplaced: usize) -> Option<String> {
    (unplaced > 0).then(|| format!(
        "{unplaced} nuclear impacts have no effect: their province has no standstill anchor or painted box"
    ))
}

#[derive(Clone, Debug, Default)]
pub struct Assets {
    entities: [Option<usize>; 4],
}

impl Assets {
    pub fn names() -> [&'static str; 4] {
        [
            NUCLEAR_ENTITY,
            THERMONUCLEAR_ENTITY,
            CRITICAL_BOMBARDMENT_ENTITY,
            MISSILE_EXPLOSION_ENTITY,
        ]
    }

    pub fn resolve(library: &ModelLibrary, warnings: &mut Vec<String>) -> Self {
        let entities = Self::names().map(|name| {
            let slot = library.slot(name);
            if slot.is_none() {
                warnings.push(format!(
                    "Impact effect entity {name} is not available: its impacts have no effect"
                ));
            }
            slot
        });
        Self { entities }
    }

    fn entity(&self, effect: Effect) -> Option<usize> {
        self.entities[effect as usize]
    }
}

#[derive(Clone, Debug)]
struct Active {
    impact: Impact,
    slot: usize,
    start: f32,
    incarnation: u64,
}

fn missile_words(incarnation: u64) -> (u32, u32) {
    let mut x = incarnation;
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    x ^= x >> 33;
    ((x >> 32) as u32, x as u32)
}

impl Active {
    fn instance(&self) -> ModelInstance {
        let (seed, identity) = match self.impact.effect {
            Effect::CriticalBombardment => (
                BOMBARDMENT_SEED ^ self.impact.id as u32,
                self.impact.id as u32,
            ),
            Effect::MissileExplosion => {
                let (high, low) = missile_words(self.incarnation);
                (MISSILE_SEED ^ high, low)
            }
            Effect::Nuclear | Effect::Thermonuclear => {
                (SEED ^ self.impact.id as u32, self.impact.id as u32)
            }
        };
        ModelInstance {
            position: self.impact.position,
            scale: 1.0,
            animation: entity_animation::named_request(IMPACT_STATE),
            animation_seed: seed,
            animation_identity: identity.wrapping_add(1).max(1),
            ..Default::default()
        }
    }

    fn key(&self) -> (usize, u32, u32) {
        let (seed, identity) = self.instance().animation_key();
        (self.slot, seed, identity)
    }
}

impl Presentation {
    pub fn visible_effect(
        &self,
        camera: Camera,
        size: [u32; 2],
        shown: impl Fn(Effect) -> bool,
    ) -> bool {
        if self.active.is_empty()
            || camera.height - WATER_HEIGHT >= camera.defines.map_objects_cutoff
        {
            return false;
        }
        let admission = Admission::new(camera, size);
        self.active
            .values()
            .any(|active| shown(active.impact.effect) && admission.admits(active.impact.bounds))
    }

    pub fn effect(&self, key: (usize, u32, u32)) -> Option<Effect> {
        self.active
            .values()
            .find(|active| active.key() == key)
            .map(|active| active.impact.effect)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Presentation {
    assets: Assets,
    active: BTreeMap<u32, Active>,
    newest: Option<u64>,
    started: u64,
}

impl Presentation {
    pub fn new(assets: Assets) -> Self {
        Self {
            assets,
            ..Default::default()
        }
    }

    pub fn receive<'a>(
        &mut self,
        hours: impl IntoIterator<Item = &'a Impacts>,
        reset: bool,
        time: f32,
    ) {
        if reset {
            self.active.clear();
            self.newest = None;
        }
        for impact in hours.into_iter().flat_map(|hour| &hour.impacts) {
            if self.newest.is_some_and(|newest| impact.id <= newest) {
                continue;
            }
            self.newest = Some(impact.id);
            self.start(impact, time);
        }
    }

    pub fn receive_explosions<'a>(
        &mut self,
        impacts: impl IntoIterator<Item = &'a Impact>,
        time: f32,
    ) {
        for impact in impacts {
            self.start(impact, time);
        }
    }

    fn start(&mut self, impact: &Impact, time: f32) {
        self.active.remove(&impact.province);
        let Some(slot) = self.assets.entity(impact.effect) else {
            return;
        };
        self.started = self.started.wrapping_add(1);
        self.active.insert(
            impact.province,
            Active {
                impact: impact.clone(),
                slot,
                start: time,
                incarnation: self.started,
            },
        );
    }

    pub fn update(
        &mut self,
        camera: Camera,
        size: [u32; 2],
        time: f32,
        played: impl Fn((usize, u32, u32)) -> Option<Option<(f32, f32)>>,
    ) -> (Vec<(usize, ModelInstance)>, Clocks) {
        let shown = camera.height - WATER_HEIGHT < camera.defines.map_objects_cutoff;
        let admission = Admission::new(camera, size);
        self.advance(shown, |bounds| admission.admits(bounds), played, time)
    }

    pub fn advance(
        &mut self,
        shown: bool,
        in_view: impl Fn([f32; 4]) -> bool,
        played: impl Fn((usize, u32, u32)) -> Option<Option<(f32, f32)>>,
        time: f32,
    ) -> (Vec<(usize, ModelInstance)>, Clocks) {
        let mut placed = Vec::new();
        let mut clocks = BTreeMap::new();
        if !shown {
            return (placed, clocks);
        }
        self.active.retain(|_, active| {
            active.start = active.start.min(time);
            let finished = match played(active.key()) {
                None => false,
                Some(None) => true,
                Some(Some((position, length))) => position >= length,
            };
            !(in_view(active.impact.bounds) && finished)
        });
        let requests = Arc::new(vec![Request {
            time: 0.0,
            phase_time: None,
            state: IMPACT_STATE.into(),
        }]);
        for active in self.active.values() {
            placed.push((active.slot, active.instance()));
            clocks.insert(
                active.key(),
                Clock {
                    time: time - active.start,
                    phase: None,
                    requests: Arc::clone(&requests),
                },
            );
        }
        (placed, clocks)
    }
}


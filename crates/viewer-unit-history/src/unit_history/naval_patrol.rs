use std::{collections::BTreeMap, sync::Arc};

use super::{MESH_FORWARD_OFFSET, ModelInstance, MovementDelta};
use viewer_gpu::{camera::Camera, province_admission::Admission};
use viewer_models::entity_animation::{MOVE, Random};
use viewer_unit_reads::model_admission::Gates;

const SHIPS_PER_REGION: usize = 8;
const START_TRIES: usize = 5;
const FAR_SHARE: f32 = 0.6;
const HEIGHT: f32 = 9.5;
const REACH: f32 = 1.0;
const LONGEST_FRAME: f32 = 0.5;

#[derive(Debug, Default)]
pub struct Waters {
    seas: BTreeMap<u32, Sea>,
    regions: BTreeMap<u32, Vec<u32>>,
}

#[derive(Debug)]
pub struct Sea {
    pub region: u32,
    pub at: [i32; 2],
    pub scale: f32,
    pub neighbours: Vec<(u32, [i32; 2])>,
}

impl Waters {
    pub fn new(mut seas: BTreeMap<u32, Sea>) -> Self {
        let region_of: BTreeMap<u32, u32> = seas.iter().map(|(&province, sea)| (province, sea.region)).collect();
        let mut regions: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for (&province, sea) in &mut seas {
            sea.neighbours.retain(|(to, _)| region_of.get(to) == Some(&sea.region));
            regions.entry(sea.region).or_default().push(province);
        }
        Self { seas, regions }
    }

    pub fn provinces(&self, region: u32) -> &[u32] {
        self.regions.get(&region).map_or(&[], Vec::as_slice)
    }

    fn place(&self, province: u32) -> [f32; 2] {
        self.seas[&province].at.map(|value| value as f32)
    }

    fn apart(&self, a: u32, b: u32) -> i64 {
        let ([ax, az], [bx, bz]) = (self.seas[&a].at, self.seas[&b].at);
        i64::from(ax - bx).pow(2) + i64::from(az - bz).pow(2)
    }

    fn target(&self, from: u32, to: u32) -> ([f32; 2], bool) {
        match self.seas[&from].neighbours.iter().find(|(near, _)| *near == to) {
            Some((_, crossing)) => (crossing.map(|value| value as f32), true),
            None => (self.place(to), false),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mission {
    pub force: u64,
    pub regions: i32,
    pub meshes: Vec<Option<usize>>,
}

impl Mission {
    fn wanted(&self) -> usize {
        (self.meshes.len() / self.regions.max(1) as usize).max(1)
    }
}

#[derive(Clone, Default)]
pub struct Sources {
    pub waters: Arc<Waters>,
    pub regions: BTreeMap<u32, Vec<Mission>>,
}

#[derive(Clone, Copy)]
struct Ship {
    force: u64,
    mesh: Option<usize>,
    identity: u32,
    epoch: u32,
    from: [f32; 2],
    at: [f32; 2],
    toward: [f32; 2],
    target: [f32; 2],
    crossing: bool,
    province: u32,
    next: u32,
    scales: [f32; 2],
    scale: f32,
    leg: f32,
    done: f32,
}

struct Region {
    random: Random,
    ships: Vec<Ship>,
    shown: bool,
}

#[derive(Default)]
pub(super) struct History {
    sources: Sources,
    bounds: Arc<BTreeMap<u32, [f32; 4]>>,
    regions: BTreeMap<u32, Region>,
}

impl History {
    pub(super) fn install(&mut self, sources: Sources, bounds: Arc<BTreeMap<u32, [f32; 4]>>) {
        if !Arc::ptr_eq(&self.sources.waters, &sources.waters) {
            self.regions.clear();
        }
        for (id, region) in &mut self.regions {
            region.shown &= sources.regions.contains_key(id);
        }
        (self.sources, self.bounds) = (sources, bounds);
    }

    pub(super) fn reset(&mut self) {
        self.regions.clear();
    }

    pub(super) fn sailing(&self) -> bool {
        self.regions.values().any(|region| region.shown && !region.ships.is_empty())
    }

    pub(super) fn advance(&mut self, (camera, viewport): (Camera, [u32; 2]), delta: f32, gates: Gates, steady: bool, identity: &mut u32) {
        let Sources { waters, regions } = &self.sources;
        if regions.is_empty() {
            return;
        }
        let view = Admission::new(camera, viewport);
        let width = camera.map.x();
        for (&id, missions) in regions {
            let seas = waters.provinces(id);
            let region = self.regions.entry(id).or_insert_with(|| Region { random: Random::new(id), ships: Vec::new(), shown: false });
            region.shown = seas.iter().any(|&province| view.admits_province(&self.bounds, province));
            if region.shown {
                region.crew(waters, seas, missions, width, steady, identity);
                region.sail(waters, width, delta, gates);
            }
        }
    }

    pub(super) fn standing(&self, scale: f32, into: &mut Vec<(usize, ModelInstance)>, moving: &mut Vec<(usize, MovementDelta)>) {
        for ship in self.regions.values().filter(|region| region.shown).flat_map(|region| &region.ships) {
            let Some(mesh) = ship.mesh else { continue };
            let base = [ship.from[0], HEIGHT, ship.from[1]];
            moving.push((
                into.len(),
                MovementDelta {
                    base,
                    at: [ship.at[0], HEIGHT, ship.at[1]],
                    turn: ship.toward[1].atan2(ship.toward[0]) + MESH_FORWARD_OFFSET,
                    scale: scale * ship.scale,
                },
            ));
            into.push((
                mesh,
                ModelInstance {
                    position: base,
                    scale: 1.0,
                    animation: MOVE,
                    animation_seed: ship.force as u32 ^ (ship.force >> 32) as u32,
                    animation_epoch: ship.epoch,
                    animation_identity: ship.identity,
                    ..ModelInstance::default()
                },
            ));
        }
    }
}

impl Region {
    fn draw(&mut self, count: usize) -> usize {
        self.random.next_word() as usize % count
    }

    fn crew(&mut self, waters: &Waters, seas: &[u32], missions: &[Mission], width: f32, steady: bool, identity: &mut u32) {
        let mut held = vec![0; missions.len()];
        for at in (0..self.ships.len()).rev() {
            let force = self.ships[at].force;
            match missions.iter().zip(&mut held).find(|(mission, held)| mission.force == force && **held < mission.wanted()) {
                Some((_, held)) => *held += 1,
                None => {
                    self.ships.swap_remove(at);
                }
            }
        }
        for (mission, held) in missions.iter().zip(held) {
            for _ in held..mission.wanted() {
                if self.ships.len() == SHIPS_PER_REGION || mission.meshes.is_empty() {
                    break;
                }
                let mesh = mission.meshes[self.draw(mission.meshes.len())];
                let province = self.start(waters, seas);
                let next = self.next(waters, province, 0);
                if next == province {
                    break;
                }
                let (target, crossing) = waters.target(province, next);
                let at = wrapped(waters.place(province), target, width);
                let scales = [province, next].map(|province| waters.seas[&province].scale);
                *identity = identity.wrapping_add(1);
                self.ships.push(Ship {
                    force: mission.force,
                    mesh,
                    identity: *identity,
                    epoch: if steady { 0 } else { *identity },
                    from: at,
                    at,
                    toward: unit(between(at, target)),
                    target,
                    crossing,
                    province,
                    next,
                    scales,
                    scale: scales[0],
                    leg: 0.0,
                    done: 0.0,
                });
            }
        }
    }

    fn start(&mut self, waters: &Waters, seas: &[u32]) -> u32 {
        let mut best = (i64::MIN, 0);
        for _ in 0..START_TRIES {
            let province = seas[self.draw(seas.len())];
            let Some(nearest) = self.ships.iter().map(|ship| waters.apart(province, ship.province)).min() else {
                return province;
            };
            if best.0 < nearest {
                best = (nearest, province);
            }
        }
        best.1
    }

    fn next(&mut self, waters: &Waters, province: u32, previous: u32) -> u32 {
        let near: Vec<u32> = waters.seas[&province].neighbours.iter().map(|&(to, _)| to).filter(|&to| to != previous).collect();
        let Some(&first) = near.first() else {
            return if previous == 0 { province } else { previous };
        };
        if self.random.fraction() >= FAR_SHARE {
            return near[self.draw(near.len())];
        }
        let mut best = (i64::MIN, first);
        for to in near {
            let furthest = self.ships.iter().map(|ship| waters.apart(to, ship.province)).max().unwrap_or(i64::MIN);
            if best.0 < furthest {
                best = (furthest, to);
            }
        }
        best.1
    }

    fn sail(&mut self, waters: &Waters, width: f32, delta: f32, gates: Gates) {
        let step = delta.min(LONGEST_FRAME) * gates.mission_speed;
        for index in 0..self.ships.len() {
            let mut ship = self.ships[index];
            let radius = gates.mission_turn_radius * ship.scale;
            if length(between(ship.at, ship.target)) <= radius + REACH {
                if ship.crossing {
                    (ship.target, ship.crossing) = (waters.place(ship.next), false);
                } else {
                    let next = self.next(waters, ship.next, ship.province);
                    (ship.province, ship.next) = (ship.next, next);
                    (ship.target, ship.crossing) = waters.target(ship.province, next);
                }
                ship.at = wrapped(ship.at, ship.target, width);
                ship.scales = [ship.scales[1], waters.seas[&ship.next].scale];
                (ship.leg, ship.done) = (0.0, 0.0);
            }
            let ahead = dot(between(ship.at, ship.target), ship.toward);
            let abeam = length(between(along(ship.at, ship.toward, ahead), ship.target));
            if ahead >= 0.0 && abeam <= gates.mission_target_size {
                ship.at = along(ship.at, ship.toward, step);
                ship.done += step;
                if ship.leg <= 0.0 {
                    (ship.leg, ship.scales[0]) = (length(between(ship.at, ship.target)), ship.scale);
                }
                ship.scale = ship.scales[0] + (ship.scales[1] - ship.scales[0]) * ship.done / ship.leg;
            } else {
                ship.turn(step, radius);
            }
            self.ships[index] = ship;
        }
    }
}

impl Ship {
    fn turn(&mut self, step: f32, radius: f32) {
        let [dx, dz] = self.toward;
        let course = between(self.at, self.target);
        let side = if dx * course[1] - dz * course[0] > 0.0 { 1.0 } else { -1.0 };
        let centre = along(self.at, [-dz, dx], side * radius);
        let cos = dot(course, self.toward) / length(course);
        let most = if cos >= 0.0 { cos.min(1.0).acos() } else { f32::INFINITY };
        let angle = side * (step / radius).min(most);
        self.at = along(centre, turned(between(centre, self.at), angle), 1.0);
        self.toward = turned(self.toward, angle);
    }
}

fn between(from: [f32; 2], to: [f32; 2]) -> [f32; 2] {
    [to[0] - from[0], to[1] - from[1]]
}

fn along(from: [f32; 2], toward: [f32; 2], by: f32) -> [f32; 2] {
    [from[0] + toward[0] * by, from[1] + toward[1] * by]
}

fn dot(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

fn length(value: [f32; 2]) -> f32 {
    value[0].hypot(value[1])
}

fn unit(value: [f32; 2]) -> [f32; 2] {
    let length = length(value);
    if length == 0.0 { value } else { value.map(|part| part / length) }
}

fn turned([x, z]: [f32; 2], angle: f32) -> [f32; 2] {
    let (sin, cos) = angle.sin_cos();
    [x * cos - z * sin, x * sin + z * cos]
}

fn wrapped(at: [f32; 2], target: [f32; 2], width: f32) -> [f32; 2] {
    [at[0] + ((target[0] - at[0]) / width).round() * width, at[1]]
}

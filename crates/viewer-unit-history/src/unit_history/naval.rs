
use std::collections::{BTreeMap, BTreeSet};

use super::{Budget, Entity, Frame, Kind, ModelInstance, Part, Target};
use viewer_runtime::{unit_class::CounterClass, unit_handle::Unit};

#[derive(Clone, Default)]
pub struct Sources {
    pub candidates: Vec<Candidate>,
    pub formations: Vec<Formation>,
    pub combats: super::naval_combat::Sources,
    pub positions: Vec<FormationPlacement>,
}

#[derive(Clone)]
pub struct FormationPlacement {
    pub force: u64,
    pub position: viewer_unit_reads::counter_move::Position,
    pub rotation: f32,
    pub scale: f32,
}

impl Sources {
}

#[derive(Clone)]
pub struct Candidate {
    pub province: u32,
    pub identity: u64,
    pub ordinal: u32,
    pub slot: u32,
    pub priority: u8,
    pub ours: bool,
    pub class: CounterClass,
    pub land_eligible: bool,
    pub sample_count: usize,
    pub next_arc: f32,
    pub route: Vec<u32>,
    pub speed: f32,
    pub min_arc: f32,
    pub arrival_allowed: bool,
    pub day: i32,
}

impl Candidate {
    fn unit(&self) -> Unit {
        match self.class {
            CounterClass::Division => Unit::Division(self.identity),
            CounterClass::RailwayGun => Unit::RailwayGun(self.identity),
            CounterClass::TaskForce => Unit::TaskForce(self.identity),
        }
    }

    fn naval(&self) -> bool {
        self.class == CounterClass::TaskForce
    }
}

#[derive(Clone)]
pub struct Hull {
    pub flags: u64,
    pub graphics: Vec<u8>,
    pub targets: [Option<Target>; 4],
}

impl Hull {
    fn occupant(&self) -> Option<u64> {
        self.targets.iter().flatten().next().map(|t| t.occupant)
    }
}

#[derive(Clone)]
pub struct Formation {
    pub identity: u64,
    pub province: u32,
    pub slot: u32,
    pub roster: Vec<Hull>,
}

impl Formation {
    pub fn targets(&self) -> impl Iterator<Item = Target> + '_ {
        self.roster
            .iter()
            .flat_map(|h| h.targets.iter().copied().flatten())
    }

    pub(super) fn update(
        &self,
        entity: &mut Entity,
        frame: Frame,
        epoch: &mut u32,
        budget: &mut Budget,
    ) {
        if let Some(hull) = self.roster.first().filter(|h| h.flags & 0x400040 != 0) {
            attach(hull, 0, entity, frame, epoch, budget);
        } else {
            entity.parts.remove(&0);
        }
        for slot in 1..=3 {
            let retained = entity.parts.get(&slot).and_then(|part| {
                self.roster.iter().find(|hull| {
                    hull.occupant() == Some(part.target.occupant) && hull.graphics == part.graphics
                })
            });
            if let Some(hull) = retained {
                refresh(hull, slot, entity);
                continue;
            }
            entity.parts.remove(&slot);
            let unused = |hull: &&Hull| {
                hull.occupant().is_some_and(|handle| {
                    !entity
                        .parts
                        .range(1..=3)
                        .any(|(_, part)| part.target.occupant == handle)
                })
            };
            let next = self
                .roster
                .iter()
                .filter(|h| h.flags & (1 << 8) != 0)
                .find(unused)
                .or_else(|| {
                    self.roster
                        .iter()
                        .filter(|h| h.flags & ((1 << 7) | (1 << 39)) != 0)
                        .find(unused)
                });
            if let Some(hull) = next {
                attach(hull, slot, entity, frame, epoch, budget);
            }
        }
    }
}

fn refresh(hull: &Hull, slot: u32, entity: &mut Entity) {
    if let (Some(target), Some(part)) = (hull.targets[slot as usize], entity.parts.get_mut(&slot)) {
        let mesh = part.target.mesh;
        let animation = part.target.instance.animation;
        part.target = target;
        part.target.mesh = mesh;
        part.target.instance.animation = animation;
    }
}

fn attach(
    hull: &Hull,
    slot: u32,
    entity: &mut Entity,
    frame: Frame,
    epoch: &mut u32,
    budget: &mut Budget,
) {
    let Some(target) = hull.targets[slot as usize] else {
        return;
    };
    if entity.parts.get(&slot).is_some_and(|part| {
        part.target.occupant == target.occupant && part.graphics == hull.graphics
    }) {
        refresh(hull, slot, entity);
    } else if budget.take() {
        let mut part = Part::new(target, epoch, frame.steady);
        part.graphics = hull.graphics.clone();
        entity.parts.insert(slot, part);
    }
}

pub(super) struct History {
    sources: Sources,
    candidates: BTreeMap<u32, Vec<usize>>,
    formations: BTreeMap<u64, usize>,
    arcs: BTreeMap<Unit, ArcState>,
    selected: BTreeSet<Unit>,
    representatives: [usize; 0x26],
}

impl Default for History {
    fn default() -> Self {
        Self {
            sources: Sources::default(),
            candidates: BTreeMap::new(),
            formations: BTreeMap::new(),
            arcs: BTreeMap::new(),
            selected: BTreeSet::new(),
            representatives: [0; 0x26],
        }
    }
}

struct ArcState {
    province: u32,
    route: Vec<u32>,
    pending_route: Vec<u32>,
    sample_count: usize,
    next_arc: f32,
    arrived: bool,
    arrival_deadline: Option<i32>,
    arc: f32,
}

impl ArcState {
    fn new(candidate: &Candidate) -> Self {
        Self {
            province: candidate.province,
            route: candidate.route.clone(),
            pending_route: Vec::new(),
            sample_count: candidate.sample_count,
            next_arc: candidate.next_arc,
            arrived: false,
            arrival_deadline: None,
            arc: 0.0,
        }
    }

    fn install(&mut self, candidate: &Candidate) {
        if self.province == candidate.province && self.route == candidate.route {
            self.arrived = false;
            self.arrival_deadline = None;
            self.sample_count = candidate.sample_count;
            self.next_arc = candidate.next_arc;
            return;
        }
        let arrived = self.sample_count != 0
            && self.route.first() == Some(&candidate.province)
            && self.route[1..] == candidate.route;
        if arrived
            && candidate.arrival_allowed
            && self
                .arrival_deadline
                .is_none_or(|deadline| candidate.day < deadline)
        {
            self.arrived = true;
            self.pending_route.clone_from(&candidate.route);
            return;
        }
        self.route.clone_from(&candidate.route);
        self.initialize(candidate);
    }

    fn initialize(&mut self, candidate: &Candidate) {
        self.province = candidate.province;
        self.sample_count = candidate.sample_count;
        self.next_arc = candidate.next_arc;
        self.arrived = false;
        self.arrival_deadline = None;
        self.arc = 0.0;
    }

    fn advance(&mut self, candidate: &Candidate, frame: Frame) {
        if self.arrived {
            self.arrival_deadline.get_or_insert(candidate.day + 6);
            self.arc = if frame.steady {
                self.next_arc
            } else {
                (self.arc + frame.delta * candidate.speed).clamp(0.0, self.next_arc)
            };
            if self.arc == self.next_arc {
                std::mem::swap(&mut self.route, &mut self.pending_route);
                self.initialize(candidate);
            }
        } else {
            self.arc = if self.route.is_empty() || self.sample_count == 0 {
                0.0
            } else if frame.steady {
                1.0
            } else {
                (self.arc + frame.delta * candidate.speed).clamp(candidate.min_arc, 1.0)
            };
        }
    }
}

impl History {
    pub(super) fn candidate_provinces(&self) -> impl Iterator<Item = u32> + '_ {
        self.candidates
            .iter()
            .filter(|(_, c)| !c.is_empty())
            .map(|(&province, _)| province)
    }

    pub(super) fn set_selection(&mut self, selected: &BTreeSet<Unit>) {
        if self.selected != *selected {
            self.selected.clone_from(selected);
        }
    }

    pub(super) fn install(&mut self, sources: Sources) {
        self.candidates.clear();
        for (index, candidate) in sources.candidates.iter().enumerate() {
            self.candidates
                .entry(candidate.province)
                .or_default()
                .push(index);
        }
        for indices in self.candidates.values_mut() {
            indices.sort_by_key(|&index| sources.candidates[index].ordinal);
        }
        self.formations = sources
            .formations
            .iter()
            .enumerate()
            .map(|(i, f)| (f.identity, i))
            .collect();
        let current: BTreeMap<_, _> = sources
            .candidates
            .iter()
            .map(|candidate| (candidate.unit(), candidate))
            .collect();
        self.arcs.retain(|key, _| current.contains_key(key));
        for (key, candidate) in current {
            self.arcs
                .entry(key)
                .and_modify(|state| state.install(candidate))
                .or_insert_with(|| ArcState::new(candidate));
        }
        self.sources = sources;
    }

    pub(super) fn reset(&mut self, provinces: Option<&BTreeSet<u32>>) {
        if provinces.is_none() {
            for candidate in &self.sources.candidates {
                let state = self.arcs.get_mut(&candidate.unit()).unwrap();
                if state.arrived {
                    std::mem::swap(&mut state.route, &mut state.pending_route);
                }
                state.initialize(candidate);
            }
        }
    }

    pub(super) fn representatives(
        &mut self,
        province: u32,
        frame: Frame,
    ) -> (impl Clone + Iterator<Item = &Formation>, Option<(u64, u64)>) {
        let mut slots: [Option<(usize, u8)>; 0x26] = [None; 0x26];
        let mut counts = [0u16; 0x26];
        for &index in self.candidates.get(&province).into_iter().flatten() {
            let candidate = &self.sources.candidates[index];
            let count = &mut counts[candidate.slot as usize];
            if *count == 0x400 {
                continue;
            }
            *count += 1;
            let state = self.arcs.get_mut(&candidate.unit()).unwrap();
            state.advance(candidate, frame);
            let candidate_arc = state.arc;
            let moving = state.sample_count != 0;
            if (candidate.naval() && !frame.shown[Kind::Ship as usize])
                || (!candidate.naval()
                    && (!candidate.land_eligible || !frame.shown[Kind::Land as usize]))
            {
                continue;
            }
            let candidate_priority = if candidate.ours && self.selected.contains(&candidate.unit())
            {
                4
            } else {
                candidate.priority
            };
            let slot = &mut slots[candidate.slot as usize];
            let Some((current, priority)) = slot else {
                *slot = Some((index, candidate_priority));
                continue;
            };
            let held = &self.sources.candidates[*current];
            let held_arc = self.arcs[&held.unit()].arc;
            if moving && candidate_arc > held_arc {
                *current = index;
            } else if candidate_priority > *priority
                || (candidate_priority == *priority && candidate.ours)
            {
                if !held.ours || candidate.ours {
                    *current = index;
                }
            } else {
                continue;
            }
            *priority = candidate_priority;
        }
        let combat_slot = if slots[9].map_or(0, |(_, priority)| priority)
            < slots[10].map_or(0, |(_, priority)| priority)
        {
            10
        } else {
            9
        };
        let combat = slots[combat_slot].and_then(|(index, _)| {
            let candidate = &self.sources.candidates[index];
            candidate
                .naval()
                .then_some(candidate)
                .and_then(|candidate| {
                    self.sources
                        .combats
                        .links
                        .get(&candidate.identity)
                        .map(|links| (links[1], links[0]))
                })
        });
        let mut count = 0;
        for (index, _) in slots.into_iter().flatten() {
            let candidate = &self.sources.candidates[index];
            if !candidate.naval() || matches!(candidate.slot, 9 | 10 | 19) {
                continue;
            }
            if let Some(&i) = self.formations.get(&candidate.identity) {
                let formation = &self.sources.formations[i];
                if formation.slot == candidate.slot && formation.province == province {
                    self.representatives[count] = i;
                    count += 1;
                }
            }
        }
        let formations = &self.sources.formations;
        (
            self.representatives[..count]
                .iter()
                .map(move |&i| &formations[i]),
            combat,
        )
    }

    pub(super) fn combat(
        &self,
        province: u32,
        selected: Option<(u64, u64)>,
    ) -> Option<super::naval_combat::Selection<'_>> {
        let (id, first) = selected?;
        let battle = self.sources.combats.battles.get(&id)?;
        let geometry = self.sources.combats.roots.get(&province)?;
        Some(super::naval_combat::Selection {
            battle,
            first,
            root: ModelInstance {
                position: geometry.position,
                scale: geometry.scale,
                rotation: geometry.rotation,
                ..battle.root.instance
            },
        })
    }
}

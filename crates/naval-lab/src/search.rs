use crate::Lab;
use crate::simulate::{Prepared, Tally};
use content_reader_key_names::equipment::ModuleXpRules;
use content_reader_script::equipment_stats::{BUILD_COST_IC_STAT, stat_index};
use naval_loadout::assemble::{applies, nation_bonuses};
use naval_loadout::design::compose;
use game_base::fixed5::SCALE;
use game_naval::dice::Dice;
use naval_setup::catalogue::{Catalogue, Role, Slot};
use naval_setup::search::{Change, Found, Goal, Limits, Point, Progress, Request, Score};
use naval_setup::wording;
use naval_setup::setup::{Boldness, Commander, Design, Edit, Group, Mission, Nation, Opening, Setup, Side, TaskForce, Track};
use rayon::prelude::*;
use std::collections::BTreeSet;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const PARENTS: usize = 16;
const BROOD: usize = 48;
const TRIAL_BATTLES: u32 = 40;
const PROVING_BATTLES: u32 = 400;
const SHOWN: usize = 8;
const SURE_WIN: f64 = 0.9;
const SAFE_WIN: f64 = 0.5;

struct Chance(Dice);

impl Chance {
    fn below(&mut self, most: usize) -> usize {
        usize::try_from(self.0.roll()).unwrap_or(0) * most / 100_000
    }

    fn pick<'a, T>(&mut self, held: &'a [T]) -> Option<&'a T> {
        if held.is_empty() { None } else { held.get(self.below(held.len())) }
    }

    fn often(&mut self, percent: i64) -> bool {
        self.0.roll() < percent * 1_000
    }
}

#[derive(Clone)]
struct Candidate {
    side: Side,
    score: Score,
    against: Vec<Score>,
    experience: i64,
    worth: f64,
    proven: bool,
}

struct Search<'a> {
    lab: &'a Lab,
    catalogue: &'a Catalogue,
    request: &'a Request,
    enemies: Vec<(String, Side)>,
    at: usize,
    prices: ModuleXpRules,
    battles: AtomicU64,
}

fn worth(goal: Goal, score: &Score, budget: f64) -> f64 {
    let cushion = (budget * 0.02).max(1.0);
    match goal {
        Goal::Trade => ((score.enemy_lost + cushion) / (score.lost + cushion)).ln(),
        Goal::WinChance => score.win - score.lost / budget.max(1.0) * 0.01,
        Goal::FewestLosses => -score.lost / budget.max(1.0) - (SAFE_WIN - score.win).max(0.0) * 10.0,
        Goal::CapitalsSunk => score.capitals_sunk - score.lost / budget.max(1.0) * 0.1,
        Goal::ConvoysSunk => score.convoys_sunk - score.lost / budget.max(1.0) * 0.1,
        Goal::CheapestWin if score.win >= SURE_WIN => 2.0 - score.cost / budget.max(1.0),
        Goal::CheapestWin => score.win,
    }
}

fn mean(scores: &[Score]) -> Score {
    let count = scores.len().max(1) as f64;
    let each = |value: fn(&Score) -> f64| scores.iter().map(value).sum::<f64>() / count;
    Score {
        cost: each(|score| score.cost),
        lost: each(|score| score.lost),
        enemy_lost: each(|score| score.enemy_lost),
        win: each(|score| score.win),
        capitals_sunk: each(|score| score.capitals_sunk),
        convoys_sunk: each(|score| score.convoys_sunk),
    }
}

fn groups(side: &Side) -> Vec<(usize, usize, usize)> {
    let mut held = Vec::new();
    for (nation, country) in side.nations.iter().enumerate() {
        for (force, task_force) in country.forces.iter().enumerate() {
            held.extend((0..task_force.ships.len()).map(|group| (nation, force, group)));
        }
    }
    held
}

fn leaders(side: &Side) -> impl Iterator<Item = &Commander> {
    side.nations.iter().flat_map(|nation| &nation.forces).map(|force| force.admiral.as_ref().unwrap_or(&side.commander))
}

fn admirals(side: &Side) -> Vec<Commander> {
    let mut held: Vec<Commander> = Vec::new();
    for admiral in leaders(side) {
        if !held.contains(admiral) {
            held.push(admiral.clone());
        }
    }
    held
}

fn succeed(side: &mut Side, was: &Commander, now: &Commander) {
    let led = side.nations.iter_mut().flat_map(|nation| &mut nation.forces).filter_map(|force| force.admiral.as_mut());
    for held in led.chain(std::iter::once(&mut side.commander)).filter(|held| *held == was) {
        held.clone_from(now);
    }
}

fn tidy(side: &mut Side) {
    for nation in &mut side.nations {
        for force in &mut nation.forces {
            force.ships.retain(|group| group.count > 0);
        }
    }
}

impl<'a> Search<'a> {
    fn setup(&self, side: &Side, enemy: &Side) -> naval_setup::setup::Setup {
        let mut setup = self.request.setup.clone();
        setup.sides[self.at] = side.clone();
        setup.sides[1 - self.at] = enemy.clone();
        setup
    }

    fn scored(&self, side: &Side, seeds: std::ops::Range<u32>, stop: &AtomicBool) -> io::Result<Option<Vec<Score>>> {
        let mut scores = Vec::with_capacity(self.enemies.len());
        for (_, enemy) in &self.enemies {
            let prepared = self.lab.prepare(&self.setup(side, enemy))?;
            if !prepared.assembled.problems.is_empty() || prepared.assembled.operation.plan.sides[self.at].ships.is_empty() {
                return Ok(None);
            }
            let cost = self.cost_of(&prepared);
            let tally = prepared.run(seeds.clone(), stop);
            self.battles.fetch_add(u64::from(tally.battles), Ordering::Relaxed);
            scores.push(self.score(&tally, cost));
        }
        Ok(Some(scores))
    }

    fn cost_of(&self, prepared: &Prepared) -> f64 {
        crate::simulate::plain(game_naval::outcome::cost(&prepared.assembled.operation.plan.sides[self.at].ships))
    }

    fn score(&self, tally: &Tally, cost: f64) -> Score {
        Score {
            cost,
            lost: tally.lost(self.at),
            enemy_lost: tally.lost(1 - self.at),
            win: tally.win(self.at),
            capitals_sunk: tally.capitals(1 - self.at),
            convoys_sunk: tally.convoys(1 - self.at),
        }
    }

    fn budget(&self) -> f64 {
        crate::simulate::plain(self.request.limits.production)
    }

    fn judged(&self, side: Side, battles: u32, stop: &AtomicBool) -> io::Result<Option<Candidate>> {
        let experience = self.experience(&side);
        let Some(against) = self.scored(&side, 0..battles, stop)? else { return Ok(None) };
        let score = mean(&against);
        let worth = worth(self.request.goal, &score, self.budget());
        Ok(Some(Candidate { side, score, against, experience, worth, proven: battles >= PROVING_BATTLES }))
    }

    fn costs(&self, side: &Side) -> Vec<Vec<f64>> {
        side.nations
            .iter()
            .map(|nation| self.lab.design_costs(&self.request.setup.edits, self.at, nation))
            .collect()
    }

    fn fits(&self, side: &mut Side, chance: &mut Chance) -> bool {
        let costs = self.costs(side);
        let budget = self.budget();
        let price = |side: &Side| -> f64 {
            side.nations
                .iter()
                .zip(&costs)
                .flat_map(|(nation, costs)| nation.forces.iter().flat_map(move |force| force.ships.iter().map(move |group| (group, costs))))
                .map(|(group, costs)| f64::from(group.count) * costs.get(group.design).copied().unwrap_or(f64::MAX))
                .sum()
        };
        let mut total = price(side);
        if !self.request.free.numbers {
            return total <= budget && !groups(side).is_empty();
        }
        let mut tries = 0;
        while total > budget && tries < 4_000 {
            tries += 1;
            let held = groups(side);
            let Some(&(nation, force, group)) = chance.pick(&held) else { return false };
            let group = &mut side.nations[nation].forces[force].ships[group];
            let over = ((total - budget) / costs[nation][group.design].max(1.0)).ceil().max(1.0) as u32;
            let cut = (group.count / 4 + 1).min(over).min(group.count);
            group.count -= cut;
            total -= f64::from(cut) * costs[nation][group.design];
            tidy(side);
        }
        if total > budget {
            return false;
        }
        if self.request.goal != Goal::CheapestWin {
            for _ in 0..24 {
                let held = groups(side);
                let Some(&(nation, force, group)) = chance.pick(&held) else { break };
                let group = &mut side.nations[nation].forces[force].ships[group];
                let cost = costs[nation][group.design];
                if total + cost <= budget {
                    group.count += 1;
                    total += cost;
                }
            }
        }
        !groups(side).is_empty()
    }

    fn known(&self, technology: Option<&String>, year: Option<i32>, researched: &BTreeSet<String>) -> bool {
        technology.is_none_or(|key| {
            researched.contains(key) || self.request.free.research && year.is_none_or(|year| year <= self.request.limits.year)
        })
    }

    fn module<'c>(&self, slot: &'c Slot, researched: &BTreeSet<String>, chance: &mut Chance) -> Option<&'c String> {
        let allowed: Vec<&String> = slot
            .modules
            .iter()
            .filter(|key| {
                self.catalogue
                    .modules
                    .get(*key)
                    .is_some_and(|module| self.known(module.technology.as_ref(), module.year, researched))
            })
            .collect();
        chance.pick(&allowed).copied()
    }

    fn redesign(&self, side: &mut Side, chance: &mut Chance) {
        let held = groups(side);
        let Some(&(nation, force, group)) = chance.pick(&held) else { return };
        let nation = &mut side.nations[nation];
        let design = nation.forces[force].ships[group].design;
        let Some(design) = nation.designs.get_mut(design) else { return };
        let Some(hull) = self.catalogue.hull(&design.hull) else { return };
        let Some(slot) = chance.pick(&hull.slots) else { return };
        let before = design.modules.clone();
        if !slot.required && chance.often(12) {
            design.modules.remove(&slot.key);
        } else if let Some(module) = self.module(slot, &nation.technologies, chance) {
            design.modules.insert(slot.key.clone(), module.clone());
            let needed = self.catalogue.modules.get(module).and_then(|held| held.technology.as_ref());
            self.learn(&mut nation.technologies, needed);
        }
        if design.modules != before {
            design.built_as = None;
            design.apart.clear();
        }
    }

    fn recount(&self, side: &mut Side, chance: &mut Chance) {
        let held = groups(side);
        let Some(&(nation, force, group)) = chance.pick(&held) else { return };
        match chance.below(4) {
            0 => {
                let count = &mut side.nations[nation].forces[force].ships[group].count;
                *count += *count / 3 + 1;
            }
            1 => {
                let count = &mut side.nations[nation].forces[force].ships[group].count;
                *count -= (*count / 3 + 1).min(*count);
            }
            2 => {
                let Some(&(other, other_force, other_group)) = chance.pick(&held) else { return };
                let moved = side.nations[nation].forces[force].ships[group].count / 2;
                side.nations[nation].forces[force].ships[group].count -= moved;
                side.nations[other].forces[other_force].ships[other_group].count += moved.max(1);
            }
            _ => self.recruit(&mut side.nations[nation], force, chance),
        }
        tidy(side);
    }

    fn recruit(&self, nation: &mut Nation, force: usize, chance: &mut Chance) {
        let used: BTreeSet<usize> = nation.forces[force].ships.iter().map(|group| group.design).collect();
        let spare: Vec<usize> = (0..nation.designs.len()).filter(|design| !used.contains(design)).collect();
        let design = if let Some(&design) = chance.pick(&spare).filter(|_| nation.designs.len() > 1) {
            design
        } else {
            let hulls: Vec<_> = self
                .catalogue
                .hulls
                .iter()
                .filter(|hull| !matches!(hull.role, Role::Convoy | Role::Support))
                .filter(|hull| self.known(hull.technology.as_ref(), hull.year, &nation.technologies))
                .filter(|hull| !nation.designs.iter().any(|design| design.hull == hull.item.key))
                .collect();
            let Some(hull) = chance.pick(&hulls).filter(|_| self.request.free.designs) else { return };
            nation.designs.push(Design { name: nation.unused_name(&hull.item.name), ..hull.default.clone() });
            let fitted = hull.default.modules.values().filter_map(|module| self.catalogue.modules.get(module)?.technology.as_ref());
            for needed in hull.technology.iter().chain(fitted) {
                self.learn(&mut nation.technologies, Some(needed));
            }
            nation.designs.len() - 1
        };
        let experience = nation.forces[force].ships.first().map_or(20_000, |group| group.experience);
        nation.forces[force].ships.push(Group {
            design,
            count: 1 + u32::try_from(chance.below(4)).unwrap_or(0),
            strength: SCALE,
            organisation: SCALE,
            crew: SCALE,
            experience,
            names: Vec::new(),
            damage: Default::default(),
            pride: false,
            medals: Default::default(),
            harm: None,
        });
    }

    fn reorder(&self, side: &mut Side, chance: &mut Chance) {
        let forces: Vec<(usize, usize)> = side
            .nations
            .iter()
            .enumerate()
            .flat_map(|(nation, held)| (0..held.forces.len()).map(move |force| (nation, force)))
            .collect();
        let Some(&(nation, force)) = chance.pick(&forces) else { return };
        let force: &mut TaskForce = &mut side.nations[nation].forces[force];
        match chance.below(if self.request.setup.conditions.opening == Opening::Hunting { 3 } else { 2 }) {
            0 => force.risk = Boldness::ALL[1 + chance.below(4)],
            1 => force.stance = u8::try_from(chance.below(5)).unwrap_or(2),
            _ => {
                force.mission =
                    *chance.pick(&[Mission::Patrol, Mission::StrikeForce, Mission::ConvoyRaiding, Mission::ConvoyEscort]).unwrap_or(&force.mission);
            }
        }
    }

    fn retrain(&self, side: &mut Side, chance: &mut Chance) {
        let Some(nation) = (0..side.nations.len()).nth(chance.below(side.nations.len())) else { return };
        let doctrine = &mut side.nations[nation].doctrine;
        if chance.often(30)
            && let Some(grand) = chance.pick(&self.catalogue.grand_doctrines)
        {
            doctrine.grand = Some(grand.item.key.clone());
            doctrine.tracks.retain(|track, _| grand.tracks.contains(track));
            return;
        }
        let tracks = self
            .catalogue
            .grand_doctrines
            .iter()
            .find(|grand| Some(&grand.item.key) == doctrine.grand.as_ref())
            .map_or_else(|| self.catalogue.tracks.iter().map(|track| track.key.clone()).collect(), |grand| grand.tracks.clone());
        let Some(track) = chance.pick(&tracks) else { return };
        let choices: Vec<_> = self.catalogue.subdoctrines.iter().filter(|held| held.track == *track).collect();
        let Some(chosen) = chance.pick(&choices) else { return };
        let rewards = self.request.limits.rewards.min(u8::try_from(chosen.rewards.len()).unwrap_or(u8::MAX));
        doctrine.tracks.insert(track.clone(), Track { subdoctrine: chosen.item.key.clone(), rewards });
    }

    fn study(&self, side: &mut Side, chance: &mut Chance) {
        let Some(nation) = (0..side.nations.len()).nth(chance.below(side.nations.len())) else { return };
        let known = &mut side.nations[nation].technologies;
        let open: Vec<_> = self
            .catalogue
            .technologies
            .iter()
            .filter(|held| !known.contains(&held.item.key) && held.year.is_none_or(|year| year <= self.request.limits.year))
            .collect();
        let Some(chosen) = chance.pick(&open) else { return };
        self.learn(known, Some(&chosen.item.key));
    }

    fn learn(&self, known: &mut BTreeSet<String>, needed: Option<&String>) {
        let mut wanted: Vec<String> = needed.filter(|_| self.request.free.research).cloned().into_iter().collect();
        while let Some(key) = wanted.pop() {
            if known.contains(&key) {
                continue;
            }
            if let Some(held) = self.catalogue.technologies.iter().find(|held| held.item.key == key) {
                wanted.extend(held.after.iter().take(if held.every { usize::MAX } else { 1 }).cloned());
            }
            known.insert(key);
        }
    }

    fn promote(&self, side: &mut Side, chance: &mut Chance) {
        let led = admirals(side);
        let Some(was) = chance.pick(&led) else { return };
        let highest = self.request.limits.admiral_level;
        let able: Vec<_> = self.request.admirals.iter().filter(|admiral| admiral.level <= highest && !led.contains(admiral)).collect();
        let now = match chance.pick(&able) {
            Some(&other) if chance.often(30) => other.clone(),
            _ => self.trained(was, chance),
        };
        succeed(side, was, &now);
    }

    fn within_level(&self, side: &mut Side, chance: &mut Chance) {
        for was in admirals(side).iter().filter(|admiral| admiral.level > self.request.limits.admiral_level) {
            succeed(side, was, &self.trained(was, chance));
        }
    }

    fn trained(&self, was: &Commander, chance: &mut Chance) -> Commander {
        let highest = self.request.limits.admiral_level;
        let mut skills = [was.attack, was.defence, was.maneuvering, was.coordination];
        let most = skills.iter().sum::<i32>() + (highest - was.level) * self.lab.skills_per_level();
        let (from, to) = (chance.below(4), chance.below(4));
        if skills.iter().sum::<i32>() >= most && skills[from] > 1 && from != to {
            skills[from] -= 1;
        }
        while skills.iter().sum::<i32>() > most
            && let Some(best) = skills.iter_mut().filter(|skill| **skill > 1).max()
        {
            *best -= 1;
        }
        if skills.iter().sum::<i32>() < most {
            skills[to] += 1;
        }
        while skills.iter().sum::<i32>() < most {
            skills[chance.below(4)] += 1;
        }
        let [attack, defence, maneuvering, coordination] = skills;
        Commander { level: highest, attack, defence, maneuvering, coordination, ..was.clone() }
    }

    fn inspire(&self, side: &mut Side, chance: &mut Chance) {
        let Some(nation) = side.nations.first_mut() else { return };
        let open: Vec<_> = self
            .catalogue
            .spirits
            .iter()
            .filter(|spirit| spirit.countries.is_empty() || spirit.countries.contains(&nation.tag))
            .filter(|spirit| spirit.cost > 0)
            .collect();
        let Some(chosen) = chance.pick(&open) else { return };
        if !nation.ideas.remove(&chosen.item.key) {
            for rival in open.iter().filter(|rival| rival.slot == chosen.slot) {
                nation.ideas.remove(&rival.item.key);
            }
            nation.ideas.insert(chosen.item.key.clone());
        }
    }

    fn experience(&self, side: &Side) -> i64 {
        let base = &self.request.setup.sides[self.at];
        let mut spent = 0;
        for (index, nation) in side.nations.iter().enumerate() {
            let was = base.nations.get(index);
            if nation.doctrine.grand != was.and_then(|held| held.doctrine.grand.clone()) {
                let grand = self.catalogue.grand_doctrines.iter().find(|held| Some(&held.item.key) == nation.doctrine.grand.as_ref());
                spent += grand.map_or(0, |held| held.cost);
            }
            for (track, chosen) in &nation.doctrine.tracks {
                let before = was.and_then(|held| held.doctrine.tracks.get(track)).map(|held| &held.subdoctrine);
                if before != Some(&chosen.subdoctrine) {
                    let held = self.catalogue.subdoctrines.iter().find(|held| held.item.key == chosen.subdoctrine);
                    spent += held.map_or(0, |held| held.cost);
                }
            }
            for idea in &nation.ideas {
                if was.is_none_or(|held| !held.ideas.contains(idea)) {
                    spent += self.catalogue.spirits.iter().find(|held| held.item.key == *idea).map_or(0, |held| held.cost);
                }
            }
            let used: BTreeSet<usize> = nation.forces.iter().flat_map(|force| &force.ships).map(|group| group.design).collect();
            for at in used {
                let Some(design) = nation.designs.get(at) else { continue };
                let before = was.and_then(|held| held.designs.get(at));
                spent += self.redesign_cost(design, before);
            }
        }
        spent
    }

    fn redesign_cost(&self, design: &Design, before: Option<&Design>) -> i64 {
        let standard;
        let before = match before.filter(|held| held.hull == design.hull) {
            Some(held) => held,
            None => {
                let Some(hull) = self.catalogue.hull(&design.hull) else { return 0 };
                standard = hull.default.clone();
                &standard
            }
        };
        let slots: BTreeSet<&String> = design.modules.keys().chain(before.modules.keys()).collect();
        slots
            .into_iter()
            .map(|slot| {
                let [target, source] = [design, before].map(|held| {
                    let module = held.modules.get(slot)?;
                    Some((module.as_bytes(), self.lab.content.equipment.module_design(module)?))
                });
                self.prices.slot(target, source, true, 0).unwrap_or(0)
            })
            .sum()
    }

    fn child(&self, parent: &Side, chance: &mut Chance) -> Option<Side> {
        let free = self.request.free;
        let kinds: Vec<fn(&Self, &mut Side, &mut Chance)> = [
            (free.numbers, Self::recount as fn(&Self, &mut Side, &mut Chance)),
            (free.numbers, Self::recount),
            (free.designs, Self::redesign),
            (free.designs, Self::redesign),
            (free.orders, Self::reorder),
            (free.doctrine, Self::retrain),
            (free.research, Self::study),
            (free.admiral, Self::promote),
            (free.spirits, Self::inspire),
        ]
        .into_iter()
        .filter_map(|(open, change)| open.then_some(change))
        .collect();
        let mut side = parent.clone();
        for _ in 0..1 + chance.below(3) {
            chance.pick(&kinds)?(self, &mut side, chance);
        }
        if free.admiral {
            self.within_level(&mut side, chance);
        }
        tidy(&mut side);
        (side != *parent && self.fits(&mut side, chance) && self.experience(&side) <= self.request.limits.navy_experience).then_some(side)
    }

    fn mixes(&self, chance: &mut Chance) -> Vec<Side> {
        let base = &self.request.setup.sides[self.at];
        if !self.request.free.numbers {
            return Vec::new();
        }
        let role = |side: &Side, (nation, force, group): (usize, usize, usize)| {
            let nation = &side.nations[nation];
            let design = nation.designs.get(nation.forces[force].ships[group].design)?;
            self.catalogue.role(design)
        };
        let mut held = Vec::new();
        for favoured in [Role::Screen, Role::Capital, Role::Submarine, Role::Carrier] {
            for (more, less) in [(6, 2), (3, 1)] {
                let mut side = base.clone();
                let mut found = false;
                for at in groups(&side) {
                    let chosen = role(&side, at) == Some(favoured);
                    found |= chosen;
                    let count = &mut side.nations[at.0].forces[at.1].ships[at.2].count;
                    *count = if chosen { *count * more } else { (*count / less).max(u32::from(less == 1)) };
                }
                tidy(&mut side);
                if found && self.fits(&mut side, chance) {
                    held.push(side);
                }
            }
        }
        held
    }

    fn name(&self, key: &str) -> String {
        let catalogue = self.catalogue;
        let named = catalogue
            .modules
            .get(key)
            .map(|held| &held.item)
            .or_else(|| catalogue.grand_doctrines.iter().map(|held| &held.item).find(|item| item.key == key))
            .or_else(|| catalogue.subdoctrines.iter().map(|held| &held.item).find(|item| item.key == key))
            .or_else(|| catalogue.technologies.iter().map(|held| &held.item).find(|item| item.key == key))
            .or_else(|| catalogue.spirits.iter().map(|held| &held.item).find(|item| item.key == key));
        named.map_or_else(|| key.to_owned(), |item| item.name.clone())
    }

    fn changes(&self, side: &Side) -> Vec<Change> {
        let base = &self.request.setup.sides[self.at];
        let mut changes = Vec::new();
        let mut note = |what: String, before: String, after: String| {
            if before != after {
                changes.push(Change { what, before, after });
            }
        };
        let none = || "None".to_owned();
        for (index, nation) in side.nations.iter().enumerate() {
            let Some(was) = base.nations.get(index) else { continue };
            let count = |held: &Nation, design: usize| -> u32 {
                held.forces.iter().flat_map(|force| &force.ships).filter(|group| group.design == design).map(|group| group.count).sum()
            };
            for (at, design) in nation.designs.iter().enumerate() {
                note(design.name.clone(), count(was, at).to_string(), count(nation, at).to_string());
                if count(nation, at) == 0 {
                    continue;
                }
                let before = was.designs.get(at);
                let hull = self.catalogue.hull(&design.hull);
                let slots: BTreeSet<&String> =
                    design.modules.keys().chain(before.into_iter().flat_map(|held| held.modules.keys())).collect();
                for slot in slots {
                    let fitted = |held: Option<&Design>| held.and_then(|held| held.modules.get(slot)).map_or_else(none, |key| self.name(key));
                    let place = hull.and_then(|hull| hull.slots.iter().find(|held| held.key == *slot)).map_or(slot, |held| &held.name);
                    if before.is_some() {
                        note(format!("{}: {place}", design.name), fitted(before), fitted(Some(design)));
                    }
                }
            }
            let named = |held: Option<&String>| held.map_or_else(none, |key| self.name(key));
            note("Grand Doctrine".into(), named(was.doctrine.grand.as_ref()), named(nation.doctrine.grand.as_ref()));
            for (track, chosen) in &nation.doctrine.tracks {
                let title = self.catalogue.tracks.iter().find(|held| held.key == *track).map_or(track, |held| &held.name);
                let before = was.doctrine.tracks.get(track).map(|held| &held.subdoctrine);
                note(title.clone(), named(before), named(Some(&chosen.subdoctrine)));
            }
            for added in nation.technologies.difference(&was.technologies) {
                note(self.name(added), "Not Researched".into(), "Researched".into());
            }
            for idea in nation.ideas.symmetric_difference(&was.ideas) {
                let (off, on) = ("Off".to_owned(), "On".to_owned());
                let (before, after) = if nation.ideas.contains(idea) { (off, on) } else { (on, off) };
                note(self.name(idea), before, after);
            }
            for (force, before) in nation.forces.iter().zip(&was.forces) {
                note(format!("{}: Engagement Risk", force.name), before.risk.name().into(), force.risk.name().into());
                note(format!("{}: Mission", force.name), before.mission.name().into(), force.mission.name().into());
                let stance = |held: &TaskForce| wording::STANCES.get(usize::from(held.stance)).copied().unwrap_or_default().to_owned();
                note(format!("{}: Carrier Planes", force.name), stance(before), stance(force));
            }
        }
        let mut told: Vec<[&Commander; 2]> = Vec::new();
        for pair in leaders(base).zip(leaders(side)).map(|(was, now)| [was, now]) {
            if told.contains(&pair) {
                continue;
            }
            told.push(pair);
            let [was, now] = pair;
            let who = if *was == base.commander { "Admiral".to_owned() } else { was.title().unwrap_or("Admiral").to_owned() };
            note(who.clone(), was.name.clone(), now.name.clone());
            for (what, before, after) in [
                ("Level", was.level, now.level),
                ("Attack", was.attack, now.attack),
                ("Defence", was.defence, now.defence),
                ("Maneuvering", was.maneuvering, now.maneuvering),
                ("Coordination", was.coordination, now.coordination),
            ] {
                note(format!("{who} {what}"), before.to_string(), after.to_string());
            }
        }
        changes
    }

    fn progress(&self, pool: &[Candidate], points: &[Point], yours: &Candidate, tried: u32, done: bool) -> Progress {
        let mut points = points.to_vec();
        for at in 0..points.len() {
            let held = points[at];
            points[at].best = !points.iter().any(|other| {
                other.lost <= held.lost && other.enemy_lost >= held.enemy_lost && (other.lost < held.lost || other.enemy_lost > held.enemy_lost)
            });
        }
        let mut leaders: Vec<&Candidate> = pool.iter().filter(|held| held.proven && held.worth >= yours.worth).take(SHOWN).collect();
        if self.request.goal == Goal::Trade {
            let trade = |held: &Candidate| held.score.trade().unwrap_or(f64::INFINITY);
            leaders.sort_by(|a, b| trade(b).total_cmp(&trade(a)));
        }
        let best = leaders
            .into_iter()
            .map(|held| Found {
                side: held.side.clone(),
                score: held.score,
                against: self.enemies.iter().map(|(name, _)| name.clone()).zip(held.against.iter().copied()).collect(),
                changes: self.changes(&held.side),
                experience: held.experience,
            })
            .collect();
        Progress {
            tried,
            planned: self.request.fleets,
            battles: self.battles.load(Ordering::Relaxed),
            yours: Some(yours.score),
            points,
            best,
            done,
            problems: Vec::new(),
        }
    }
}

fn priced(stat: &str) -> bool {
    stat_index(stat.as_bytes()) == Ok(Some(BUILD_COST_IC_STAT))
}

impl Lab {
    fn design_costs(&self, edits: &[Edit], side: usize, nation: &Nation) -> Vec<f64> {
        let read = self.reading(|| {
            let bonuses = nation_bonuses(&self.content, nation);
            let cost = |design: &Design| {
                let typed = edits.iter().rev().find_map(|edit| match edit {
                    Edit::Stat { reach, name, value } if priced(name) && applies(reach, side, &nation.tag, &design.name) => Some(*value),
                    _ => None,
                });
                if let Some(cost) = typed {
                    return Ok(crate::simulate::plain(cost));
                }
                let composed = compose(&self.content, design, &bonuses.of_design(&self.content, design)?)?;
                Ok::<_, String>(composed.stats.get(BUILD_COST_IC_STAT).copied().map_or(0.0, crate::simulate::plain))
            };
            Ok(nation.designs.iter().map(|design| cost(design).unwrap_or(f64::MAX)).collect())
        });
        read.unwrap_or_default()
    }

    pub fn limits(&self, setup: &Setup, side: u8) -> io::Result<Limits> {
        let prepared = self.prepare(setup)?;
        let ships = &prepared.assembled.operation.plan.sides[usize::from(side.min(1))].ships;
        Ok(Limits::usual(setup, side, game_naval::outcome::cost(ships)))
    }

    fn skills_per_level(&self) -> i32 {
        self.content.defines.int32("NMilitary", "COMMANDER_LEVEL_UP_STAT_COUNT").unwrap_or(0)
    }

    pub fn search(&self, catalogue: &Catalogue, request: &Request, stop: &AtomicBool, mut shown: impl FnMut(Progress)) -> io::Result<()> {
        let at = usize::from(request.side.min(1));
        let mut enemies = vec![("Enemy On Screen".to_owned(), request.setup.sides[1 - at].clone())];
        enemies.extend(request.enemies.iter().cloned());
        let search = Search { lab: self, catalogue, request, enemies, at, prices: ModuleXpRules::load(&self.content.defines)?, battles: AtomicU64::new(0) };
        let base = request.setup.sides[at].clone();
        let Some(yours) = self.working(|| search.judged(base.clone(), PROVING_BATTLES, stop))? else {
            shown(Progress { done: true, problems: vec!["Your fleet has no ships that can fight.".into()], ..Progress::default() });
            return Ok(());
        };
        let mut chance = Chance(Dice::new(request.fleets ^ 0x9e37));
        let mut points = Vec::new();
        let mut pool: Vec<Candidate> = Vec::new();
        let mut fitted = base.clone();
        let mut waiting = search.mixes(&mut chance);
        if search.fits(&mut fitted, &mut chance) {
            waiting.insert(0, fitted);
        }
        if request.free.admiral {
            waiting.iter_mut().for_each(|side| search.within_level(side, &mut chance));
        }
        let mut tried = 0;
        while tried < request.fleets && !stop.load(Ordering::Relaxed) {
            let mut idle = 0;
            while waiting.len() < BROOD && idle < BROOD * 8 {
                let parent = if pool.is_empty() || chance.often(5) { &base } else { &pool[chance.below(pool.len())].side };
                match search.child(parent, &mut chance) {
                    Some(side) if !waiting.contains(&side) && !pool.iter().any(|held| held.side == side) => waiting.push(side),
                    _ => idle += 1,
                }
            }
            if waiting.is_empty() {
                break;
            }
            let left = usize::try_from(request.fleets - tried).unwrap_or(usize::MAX);
            let brood: Vec<Side> = waiting.drain(..waiting.len().min(left)).collect();
            let judged: Vec<Candidate> = self.working(|| {
                brood.into_par_iter().filter_map(|side| search.judged(side, TRIAL_BATTLES, stop).transpose()).collect::<io::Result<_>>()
            })?;
            if stop.load(Ordering::Relaxed) {
                break;
            }
            tried += judged.len().max(1) as u32;
            points.extend(judged.iter().map(|held| Point {
                lost: held.score.lost,
                enemy_lost: held.score.enemy_lost,
                win: held.score.win,
                best: false,
            }));
            pool.extend(judged.into_iter().filter(|held| held.score.cost <= search.budget()));
            pool.sort_by(|a, b| b.worth.total_cmp(&a.worth));
            pool.truncate(PARENTS);
            self.working(|| search.prove(&mut pool, stop))?;
            shown(search.progress(&pool, &points, &yours, tried, false));
        }
        shown(search.progress(&pool, &points, &yours, tried, true));
        Ok(())
    }
}

impl Search<'_> {
    fn prove(&self, pool: &mut [Candidate], stop: &AtomicBool) -> io::Result<()> {
        let fresh: Vec<(usize, Candidate)> = pool
            .iter()
            .enumerate()
            .take(SHOWN / 2)
            .filter(|(_, held)| !held.proven)
            .map(|(at, held)| (at, held.side.clone()))
            .collect::<Vec<_>>()
            .into_par_iter()
            .filter_map(|(at, side)| match self.judged(side, PROVING_BATTLES, stop) {
                Ok(held) => held.map(|held| Ok((at, held))),
                Err(error) => Some(Err(error)),
            })
            .collect::<io::Result<_>>()?;
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        for (at, held) in fresh {
            pool[at] = held;
        }
        pool.sort_by(|a, b| b.worth.total_cmp(&a.worth));
        Ok(())
    }
}

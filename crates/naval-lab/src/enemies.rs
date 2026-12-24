use crate::navy::{Muster, Quarters, Starts};
use content_reader_layers::parallel;
use naval_setup::catalogue::Role;
use naval_setup::setup::{Convoys, Group, Mission, Side};
use std::collections::{BTreeMap, BTreeSet};
use std::io;

const GREATEST: usize = 4;
const COMPARED: usize = 8;
const RAIDERS: u32 = 4;
const CONVOY: u32 = 30;

struct Power {
    name: String,
    muster: Muster,
    costs: Vec<i64>,
    roles: Vec<BTreeSet<Role>>,
}

#[derive(Clone, Copy)]
struct Found<'a> {
    ships: u32,
    cost: i64,
    power: &'a Power,
    at: usize,
}

type Wanted = fn(&BTreeSet<Role>, u32) -> bool;

impl Power {
    fn cost(&self) -> i64 {
        self.costs.iter().sum()
    }

    fn found(&self, wanted: Wanted) -> impl Iterator<Item = Found<'_>> {
        let forces = self.muster.nation.forces.iter().enumerate();
        forces
            .map(|(at, force)| Found { ships: force.ships.iter().map(|group: &Group| group.count).sum(), cost: self.costs[at], power: self, at })
            .filter(move |found| wanted(&self.roles[found.at], found.ships))
    }

    fn main_fleet(&self) -> Vec<usize> {
        let of = |fleet: usize| (0..self.costs.len()).filter(move |&at| self.muster.fleets[at] == fleet);
        let heavy = |at: usize| self.roles[at].contains(&Role::Capital) || self.roles[at].contains(&Role::Carrier);
        let fleets: BTreeSet<usize> = self.muster.fleets.iter().copied().filter(|&fleet| of(fleet).any(heavy)).collect();
        let main = fleets.into_iter().max_by_key(|&fleet| of(fleet).map(|at| self.costs[at]).sum::<i64>());
        let surface = |at: &usize| self.roles[*at].iter().any(|role| !matches!(role, Role::Submarine | Role::Support));
        main.map(|fleet| of(fleet).filter(surface).collect()).unwrap_or_default()
    }

    fn side(&self, quarters: &Quarters<'_>, chosen: &[usize], mission: Mission) -> Side {
        let mut side = self.muster.side(quarters.content, chosen);
        for force in side.nations.iter_mut().flat_map(|nation| &mut nation.forces) {
            force.mission = mission;
        }
        side
    }
}

fn typical<'a>(powers: &'a [Power], cheap: bool, wanted: Wanted) -> Option<Found<'a>> {
    let mut found: Vec<Found<'a>> = powers.iter().take(COMPARED).flat_map(|power| power.found(wanted)).collect();
    found.sort_by_key(|found| (found.ships, if cheap { found.cost } else { -found.cost }));
    let middle = found.get(found.len() / 2)?.ships;
    found.into_iter().find(|found| found.ships == middle)
}

fn raiders(powers: &[Power]) -> Option<Found<'_>> {
    let wanted: Wanted = |roles, ships| {
        ships <= RAIDERS && roles.contains(&Role::Capital) && roles.iter().all(|role| matches!(role, Role::Capital | Role::Screen))
    };
    powers.iter().take(COMPARED).flat_map(|power| power.found(wanted)).max_by_key(|found| found.cost)
}

#[derive(Default)]
pub(crate) struct Enemies {
    pub sides: Vec<(String, Side)>,
    pub navies: BTreeMap<String, i64>,
}

pub(crate) fn read(quarters: &Quarters<'_>, starts: &[Starts<'_>], tags: &[String]) -> io::Result<Enemies> {
    let mut enemies = Enemies::default();
    for starts in starts {
        let read = parallel::map(tags, |tag| -> io::Result<Option<Power>> {
            let Some(start) = starts.get(tag)?.filter(|start| start.ships().next().is_some()) else { return Ok(None) };
            let muster = quarters.muster(starts, &start)?;
            let forces = &muster.nation.forces;
            let costs = forces.iter().map(|force| muster.cost(quarters.content, force)).collect();
            let roles = forces.iter().map(|force| force.ships.iter().filter_map(|group| muster.role(quarters.content, group)).collect()).collect();
            Ok(Some(Power { name: quarters.country(&start), costs, roles, muster }))
        });
        let mut powers: Vec<Power> = Vec::new();
        for power in read {
            powers.extend(power?);
        }
        powers.sort_by_key(|power| (-power.cost(), power.name.clone()));
        for power in &powers {
            let held = enemies.navies.entry(power.muster.nation.tag.clone()).or_default();
            *held = power.cost().max(*held);
        }
        let year = starts.date.0;
        for power in powers.iter().take(GREATEST) {
            let main = power.main_fleet();
            if !main.is_empty() {
                enemies.sides.push((format!("{} {year}: main fleet", power.name), power.side(quarters, &main, Mission::StrikeForce)));
            }
        }
        for (what, mission, convoys, found) in [
            ("raiders", Mission::ConvoyRaiding, 0, raiders(&powers)),
            ("submarine pack", Mission::ConvoyRaiding, 0, typical(&powers, false, |roles, _| roles.iter().eq([&Role::Submarine]))),
            ("convoy", Mission::ConvoyEscort, CONVOY, typical(&powers, true, |roles, _| roles.iter().eq([&Role::Screen]))),
        ] {
            if let Some(Found { power, at, .. }) = found {
                let mut side = power.side(quarters, &[at], mission);
                if let Some(nation) = side.nations.first_mut().filter(|_| convoys > 0) {
                    nation.convoys.push(Convoys { count: convoys, ..Convoys::default() });
                }
                enemies.sides.push((format!("{} {year}: {what}", power.name), side));
            }
        }
    }
    Ok(enemies)
}

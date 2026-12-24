//! Setups drawn from a seed over the whole of `Setup`: what a user can click together, what a recording can hold, and what only a typed code can.
//! They come from the game that is open: its designs, technologies, spirits, traits, medals, aces, settings.

use crate::asked::{Opened, line};
use crate::navy;
use game_naval::dice::Dice;
use game_naval::factors::Factor;
use game_naval::ship::Stat;
use naval_loadout::assemble::assemble;
use naval_setup::SCALE;
use naval_setup::catalogue::{Catalogue, Role};
use naval_setup::setup::{
    AirGroup, Attacker, Boldness, Cargo, Commander, Conditions, Convoys, Design, Doctrine, Edit, Group, Headquarters, Interception, Maker, Mission, Nation, OWN_BONUSES, Opening, Reach, RepairPriority,
    Setup, Side, TaskForce, Track, Weather,
};
use std::collections::{BTreeMap, BTreeSet};

struct Chance(Dice);

impl Chance {
    fn below(&mut self, most: usize) -> usize {
        usize::try_from(self.0.roll()).unwrap_or(0) * most / 100_000
    }

    /// Both ends can come.
    fn between(&mut self, from: i64, to: i64) -> i64 {
        let drawn = i128::from(self.0.roll()) * 100_000 + i128::from(self.0.roll());
        from + i64::try_from(drawn * (i128::from(to) - i128::from(from) + 1) / 10_000_000_000).unwrap_or(0)
    }

    fn small(&mut self, from: i32, to: i32) -> i32 {
        i32::try_from(self.between(from.into(), to.into())).unwrap_or(from)
    }

    fn count(&mut self, from: u32, to: u32) -> u32 {
        u32::try_from(self.between(from.into(), to.into())).unwrap_or(from)
    }

    fn often(&mut self, percent: i64) -> bool {
        self.0.roll() < percent * 1_000
    }

    fn some<T>(&mut self, percent: i64, made: impl FnOnce(&mut Self) -> T) -> Option<T> {
        if self.often(percent) { Some(made(self)) } else { None }
    }

    fn pick<'a, T>(&mut self, held: &'a [T]) -> Option<&'a T> {
        held.get(self.below(held.len()))
    }

    fn picks<T: Clone>(&mut self, held: &[T], most: usize) -> Vec<T> {
        (0..self.below(most + 1)).filter_map(|_| self.pick(held).cloned()).collect()
    }

    fn share(&mut self) -> i64 {
        match self.below(20) {
            0 => 0,
            1..=8 => SCALE,
            9 => 1,
            _ => self.between(0, SCALE),
        }
    }

    fn bonus(&mut self) -> i64 {
        if self.often(5) { self.between(-3 * SCALE, 10 * SCALE) } else { self.between(-60_000, 150_000) }
    }
}

struct Pool<'a> {
    catalogue: &'a Catalogue,
    nations: Vec<Nation>,
    admirals: Vec<Commander>,
    settings: Vec<(String, String, Vec<i64>)>,
    spirits: Vec<String>,
    traits: Vec<String>,
    medals: Vec<String>,
    aces: Vec<String>,
    parts: Vec<String>,
    aids: Vec<String>,
}

pub fn write(opened: &Opened, count: usize, seed: u32, navies: usize) -> Result<String, String> {
    let (lab, catalogue) = (&opened.bench.lab, &*opened.bench.catalogue);
    let mut nations: Vec<Nation> = Vec::new();
    let mut admirals: Vec<Commander> = Vec::new();
    for country in &catalogue.countries {
        for &year in &catalogue.years {
            if let Ok(held) = lab.navy(&country.tag, year) {
                admirals.extend(held.admirals.into_iter().take(6));
                nations.extend(held.side.nations.into_iter().filter(|nation| !nation.designs.is_empty()));
            }
        }
        if nations.len() >= navies {
            break;
        }
    }
    if catalogue.countries.iter().any(|country| country.tag == navy::OWN) {
        for tag in [navy::OWN, navy::RIVAL] {
            let mut nation = navy::fleet(tag, "Patrol", "Medium", &[])["nations"][0].take();
            nation["designs"].as_array_mut().ok_or("the made-up designs are a list")?.push(navy::tender());
            let nation: Nation = serde_json::from_value(nation).map_err(|error| error.to_string())?;
            nations.extend(std::iter::repeat_n(nation, 3));
        }
    }
    let first = Setup { sides: [0, 1].map(|at: usize| Side { nations: nations.get(at).cloned().into_iter().collect(), ..Side::default() }), ..Setup::default() };
    let settings = lab.scoped(|| assemble(&lab.content, &first)).map_err(|error| error.to_string())?.settings;
    let keys = |held: &[naval_setup::catalogue::Named]| held.iter().map(|held| held.key.clone()).collect::<Vec<_>>();
    let pool = Pool {
        catalogue,
        nations,
        admirals,
        settings,
        spirits: catalogue.spirits.iter().map(|held| held.item.key.clone()).collect(),
        traits: keys(&catalogue.traits),
        medals: keys(&catalogue.medals),
        aces: catalogue.aces.iter().map(|held| held.item.key.clone()).collect(),
        parts: keys(&catalogue.parts),
        aids: lab.content.units.supports.values().flatten().flat_map(|(name, _)| [format!("{name}_factor"), format!("{name}_value_factor")]).collect::<BTreeSet<_>>().into_iter().collect(),
    };
    eprintln!("{} nations, {} admirals, {} settings, {} spirits, {} traits, {} medals, {} aces, {} parts, aids {:?}", pool.nations.len(), pool.admirals.len(), pool.settings.len(), pool.spirits.len(),
        pool.traits.len(), pool.medals.len(), pool.aces.len(), pool.parts.len(), pool.aids);
    Ok((0..count).map(|at| {
        let mut chance = Chance(Dice::new(seed.wrapping_mul(1_000_003).wrapping_add(u32::try_from(at).unwrap_or(0))));
        line(&format!("made-{at}"), &pool.setup(&mut chance))
    }).collect())
}

impl Pool<'_> {
    fn setup(&self, chance: &mut Chance) -> Setup {
        let mut setup = Setup { name: String::new(), sides: [self.side(chance), self.side(chance)], conditions: self.conditions(chance), edits: Vec::new() };
        if chance.often(30) {
            for _ in 0..=chance.below(4) {
                let edit = self.edit(&setup, chance);
                setup.edits.push(edit);
            }
        }
        setup
    }

    fn side(&self, chance: &mut Chance) -> Side {
        let countries = if chance.often(20) { 2 } else { 1 };
        let mut nations: Vec<Nation> = (0..countries).filter_map(|_| self.nation(chance)).collect();
        if chance.often(30)
            && let Some(group) = nations.iter_mut().flat_map(|nation| &mut nation.forces).flat_map(|force| &mut force.ships).next()
        {
            group.pride = true;
        }
        Side {
            nations,
            commander: if chance.often(75) { self.admiral(chance) } else { Commander::default() },
            radar: chance.some(50, Chance::share).unwrap_or(0),
            mines: chance.some(40, Chance::share).unwrap_or(0),
            air_superiority: chance.some(30, Chance::share).unwrap_or(0),
            admirals: Vec::new(),
            disengages: chance.some(12, |chance| vec![chance.count(0, 20)]).unwrap_or_default(),
            gaps: Vec::new(),
        }
    }

    fn admiral(&self, chance: &mut Chance) -> Commander {
        let mut held = match chance.pick(&self.admirals) {
            Some(held) if chance.often(50) => held.clone(),
            _ => Commander { name: format!("Admiral {}", chance.below(1_000)), ..Commander::default() },
        };
        held.level = chance.small(0, 5);
        held.experience = chance.some(50, |chance| chance.between(0, 300 * SCALE)).unwrap_or(0);
        held.fleet_ships = chance.some(30, |chance| chance.count(1, 250)).unwrap_or(0);
        held.fleet_task_forces = chance.some(30, |chance| chance.count(1, 30)).unwrap_or(0);
        held.rests = chance.some(25, |chance| chance.count(1, 60)).unwrap_or(0);
        [held.attack, held.defence, held.maneuvering, held.coordination] = [(); 4].map(|()| chance.small(0, 5));
        if chance.often(60) {
            held.traits = chance.picks(&self.traits, 3);
        }
        held
    }

    fn nation(&self, chance: &mut Chance) -> Option<Nation> {
        let mut nation = chance.pick(&self.nations)?.clone();
        (nation.forces, nation.planes, nation.convoys, nation.headquarters) = Default::default();
        let known: Vec<String> = self.catalogue.technologies.iter().map(|held| held.item.key.clone()).collect();
        nation.technologies.extend(chance.picks(&known, 8));
        nation.ideas.extend(chance.picks(&self.spirits, 3));
        if chance.often(50) {
            nation.doctrine = self.doctrine(chance);
        }
        if chance.often(10) {
            nation.other_doctrines.push(self.doctrine(chance));
        }
        if chance.often(35) {
            let mut own: BTreeMap<String, i64> = (0..=chance.below(8)).filter_map(|_| Some((chance.pick(Factor::ALL)?.name().to_owned(), chance.bonus()))).collect();
            for name in ["unit_medal_effectiveness", "skill_bonus_factor"].into_iter().chain(self.aids.iter().map(String::as_str)) {
                if chance.often(25) {
                    own.insert(name.to_owned(), chance.bonus());
                }
            }
            nation.bonuses.insert(OWN_BONUSES.into(), own);
        }
        if chance.often(20) {
            nation.targets.insert(format!("{}.ZZ_DREADED_RIVAL", navy::OWN), chance.pick(&[navy::RIVAL, navy::OWN, "ZZC"]).map_or_else(String::new, |tag| (*tag).to_owned()));
        }
        for design in &mut nation.designs {
            self.refitted(design, chance);
        }
        for at in 0..=chance.below(4) {
            let force = self.force(&nation, at, chance);
            nation.forces.push(force);
        }
        nation.convoys = chance.some(35, |chance| {
            (0..=chance.below(3)).map(|_| Convoys { count: chance.count(0, 20), arrives: chance.some(40, |chance| chance.count(1, 9)).unwrap_or(0), cargo: *chance.pick(&Cargo::ALL).unwrap_or(&Cargo::Trade) }).collect()
        }).unwrap_or_default();
        nation.headquarters = chance.some(10, |chance| vec![Headquarters { attack: chance.small(0, 5), defence: chance.small(0, 5), maneuvering: chance.small(0, 5), coordination: chance.small(0, 5) }]).unwrap_or_default();
        nation.planes = self.planes(&nation, chance);
        Some(nation)
    }

    fn doctrine(&self, chance: &mut Chance) -> Doctrine {
        let grand = chance.pick(&self.catalogue.grand_doctrines);
        let tracks: &[String] = grand.map_or(&[], |held| &held.tracks);
        let mut doctrine = Doctrine { grand: grand.map(|held| held.item.key.clone()), tracks: BTreeMap::new() };
        for track in tracks {
            let open: Vec<_> = self.catalogue.subdoctrines.iter().filter(|held| held.track == *track).collect();
            if let Some(held) = chance.pick(&open) {
                doctrine.tracks.insert(track.clone(), Track { subdoctrine: held.item.key.clone(), rewards: u8::try_from(chance.below(held.rewards.len() + 1)).unwrap_or(0) });
            }
        }
        doctrine
    }

    fn refitted(&self, design: &mut Design, chance: &mut Chance) {
        let Some(hull) = self.catalogue.hull(&design.hull) else { return };
        if chance.often(30)
            && let Some(slot) = chance.pick(&hull.slots)
            && let Some(module) = chance.pick(&slot.modules)
        {
            design.modules.insert(slot.key.clone(), module.clone());
        }
        if chance.often(25)
            && let Some(upgrade) = chance.pick(&hull.upgrades)
        {
            let most = self.catalogue.upgrades.get(upgrade).map_or(1, |held| held.most);
            design.upgrades.insert(upgrade.clone(), u8::try_from(chance.below(usize::from(most) + 1)).unwrap_or(0));
        }
        if chance.often(15)
            && let Some(maker) = chance.pick(&self.catalogue.designers)
        {
            let traits: Vec<String> = maker.traits.iter().map(|held| held.key.clone()).collect();
            design.maker = Some(Maker { organisation: maker.item.key.clone(), traits: chance.picks(&traits, 3).into_iter().collect() });
        }
        if chance.often(10) {
            design.built_as = chance.pick(&hull.classes).map(|held| held.key.clone());
        }
        if chance.often(10)
            && let Some(&(_, name)) = chance.pick(&Stat::ALL)
        {
            design.apart.insert(name.to_owned(), chance.between(-20_000, 50_000));
        }
    }

    fn force(&self, nation: &Nation, at: usize, chance: &mut Chance) -> TaskForce {
        let ships = (0..=chance.below(4)).map(|_| self.group(nation, chance)).collect();
        TaskForce {
            name: format!("{} {at}", nation.tag),
            mission: *chance.pick(&Mission::ALL).unwrap_or(&Mission::Patrol),
            risk: *chance.pick(&Boldness::ALL).unwrap_or(&Boldness::Medium),
            stance: u8::try_from(chance.below(5)).unwrap_or(2),
            fuel: if chance.often(70) { SCALE } else { chance.share() },
            supply: if chance.often(70) { SCALE } else { chance.share() },
            arrives: chance.some(35, |chance| chance.small(-2, 14)).unwrap_or(0),
            lines_up: chance.some(15, |chance| chance.count(0, 12)),
            repair: *chance.pick(&RepairPriority::ALL).unwrap_or(&RepairPriority::Low),
            efficiency: if chance.often(60) { SCALE } else { chance.share() },
            admiral: chance.some(40, |chance| self.admiral(chance)),
            leaving: chance.often(12),
            ordered_out: chance.some(12, |chance| chance.count(0, 25)),
            identity: chance.some(15, |chance| 1 + chance.below(3) as u64),
            ships,
        }
    }

    fn group(&self, nation: &Nation, chance: &mut Chance) -> Group {
        let design = chance.below(nation.designs.len());
        let count = if chance.often(3) { chance.count(20, 60) } else { chance.count(1, 5) };
        let names = if chance.often(20) { (0..count.min(3)).map(|at| format!("Ship {at} of {}", chance.below(1_000))).collect() } else { Vec::new() };
        Group {
            design,
            count,
            strength: if chance.often(70) { SCALE } else { chance.between(1_000, SCALE) },
            organisation: if chance.often(65) { SCALE } else { chance.share() },
            crew: if chance.often(75) { SCALE } else { chance.share() },
            experience: chance.share(),
            names,
            damage: chance.some(15, |chance| chance.picks(&self.parts, 3).into_iter().map(|part| (part, chance.count(1, 3))).collect()).unwrap_or_default(),
            pride: false,
            medals: chance.some(15, |chance| chance.picks(&self.medals, 2).into_iter().collect()).unwrap_or_default(),
            medal_bonuses: chance.some(10, |chance| chance.pick(Factor::ALL).map(|factor| (factor.name().to_owned(), chance.between(-10_000, 60_000))).into_iter().collect()).unwrap_or_default(),
            harm: None,
        }
    }

    fn planes(&self, nation: &Nation, chance: &mut Chance) -> Vec<AirGroup> {
        let sails = |design: usize| nation.designs.get(design).and_then(|design| self.catalogue.role(design));
        let mut decks: Vec<String> = Vec::new();
        for (force_at, force) in nation.forces.iter().enumerate() {
            for (group_at, group) in force.ships.iter().enumerate().filter(|(_, group)| sails(group.design) == Some(Role::Carrier)) {
                decks.extend(nation.ship_names(force_at, group_at).into_iter().take(usize::try_from(group.count).unwrap_or(0)));
            }
        }
        if !chance.often(if decks.is_empty() { 35 } else { 85 }) {
            return Vec::new();
        }
        (0..=chance.below(4)).map(|at| self.wing(at, &decks, chance)).collect()
    }

    fn wing(&self, at: usize, decks: &[String], chance: &mut Chance) -> AirGroup {
        let carrier = !decks.is_empty() && chance.often(70);
        let fighter = chance.often(35);
        let mut group = AirGroup {
            name: format!("Wing {at}"),
            identity: chance.some(25, |chance| 1 + chance.below(4) as u64),
            planes: chance.small(0, if carrier { 120 } else { 400 }),
            fighter,
            carrier,
            patrol: !carrier && chance.often(15),
            surface_detection: chance.between(0, 30 * SCALE),
            submarine_detection: chance.between(0, 10 * SCALE),
            equipment: None,
            aboard: if chance.often(40) { chance.pick(decks).cloned() } else { None },
            strike_attack: if fighter { 0 } else { chance.between(0, 60 * SCALE) },
            strike_targeting: if fighter { 0 } else { chance.between(0, 40 * SCALE) },
            air_attack: chance.between(0, 40 * SCALE),
            air_defence: chance.between(0, 30 * SCALE),
            agility: chance.between(0, 80 * SCALE),
            speed: chance.between(100 * SCALE, 700 * SCALE),
            night_penalty: chance.some(20, |chance| chance.between(-SCALE, 0)).unwrap_or(0),
            getting_through: if chance.often(70) { SCALE } else { chance.share() },
            intercepted: Vec::new(),
            away: chance.often(20),
            let_in: chance.some(15, Chance::share),
            joins: chance.some(20, |chance| chance.small(-5, 15)),
            leaves: chance.some(20, |chance| chance.small(0, 40)),
            idle: chance.some(12, |chance| vec![[chance.small(0, 10), chance.small(5, 30)]]).unwrap_or_default(),
            ace: chance.some(20, |chance| chance.pick(&self.aces).cloned()).flatten(),
            unhelped: BTreeMap::new(),
            helped: BTreeMap::new(),
            flight: chance.some(20, |chance| chance.count(0, 2)),
            flown: None,
        };
        if chance.often(60)
            && let Some(plane) = chance.pick(&self.catalogue.planes)
        {
            let AirGroup { name: _, identity, planes, carrier: _, patrol, aboard, night_penalty: _, getting_through, intercepted: _, away, let_in, joins, leaves, idle, ace, flight, .. } = group;
            group = AirGroup { identity, planes, carrier: carrier && plane.group.carrier, patrol: patrol && !carrier, aboard, getting_through, away, let_in, joins, leaves, idle, ace, flight, ..plane.group.clone() };
        }
        if !group.carrier && chance.often(20) {
            group.intercepted = (0..=chance.below(4)).map(|_| Interception {
                hour: chance.small(0, 30),
                disruption: chance.between(0, 100 * SCALE),
                attack: chance.between(-20_000, 40_000),
                defence: chance.between(-20_000, 40_000),
                night: chance.between(-30_000, 30_000),
                weather: chance.between(-30_000, 30_000),
                places: chance.small(0, 200),
                free: chance.small(0, 200),
            }).collect();
        }
        group
    }

    fn conditions(&self, chance: &mut Chance) -> Conditions {
        let weather = |chance: &mut Chance| *chance.pick(&Weather::ALL).unwrap_or(&Weather::Clear);
        let mapped = chance.often(20);
        Conditions {
            terrain: chance.pick(&self.catalogue.terrains).map_or_else(|| "ocean".into(), |held| held.key.clone()),
            region: if mapped { Some(chance.count(1, 300)) } else { None },
            game_hour: if mapped { Some(chance.small(0, 60_000)) } else { None },
            place: if mapped { Some([chance.between(-2 * SCALE, 2 * SCALE), chance.between(-4 * SCALE, 4 * SCALE)]) } else { None },
            weather: if chance.often(50) { Weather::Clear } else { weather(chance) },
            weather_changes: chance.some(25, |chance| (0..=chance.below(3)).map(|_| (chance.small(0, 30), weather(chance))).collect()).unwrap_or_default(),
            arctic_water: chance.often(12),
            year: chance.small(1936, 1948),
            month: u8::try_from(chance.count(1, 12)).unwrap_or(1),
            day: u8::try_from(chance.count(1, 28)).unwrap_or(1),
            start_hour: u8::try_from(chance.count(0, 23)).unwrap_or(0),
            sunrise: u8::try_from(chance.count(0, 9)).unwrap_or(0),
            sunset: u8::try_from(chance.count(15, 24)).unwrap_or(24),
            decryption: chance.some(40, |chance| chance.between(-SCALE, SCALE)).unwrap_or(0),
            dominance: if chance.often(40) { SCALE / 2 } else { chance.share() },
            search_days: u16::try_from(chance.count(1, 45)).unwrap_or(30),
            opening: if chance.often(50) { Opening::InBattle } else { Opening::Hunting },
            attacker: *chance.pick(&Attacker::ALL).unwrap_or(&Attacker::Either),
        }
    }

    fn edit(&self, setup: &Setup, chance: &mut Chance) -> Edit {
        if chance.often(50)
            && let Some((section, key, values)) = chance.pick(&self.settings)
        {
            let part = *chance.pick(&[0, 50_000, 80_000, 95_000, 110_000, 130_000, 200_000, -SCALE]).unwrap_or(&SCALE);
            return Edit::Setting { section: section.clone(), key: key.clone(), values: values.iter().map(|value| value * part / SCALE).collect() };
        }
        let side = chance.below(2);
        let reach = match chance.below(3) {
            0 => Reach::Everyone,
            1 => Reach::Side(u8::from(side == 1)),
            _ => setup.sides[side].nations.first().and_then(|nation| Some(Reach::Design(u8::from(side == 1), nation.tag.clone(), chance.pick(&nation.designs)?.name.clone()))).unwrap_or(Reach::Everyone),
        };
        if chance.often(50) {
            Edit::Factor { reach, name: chance.pick(Factor::ALL).map_or_else(String::new, |factor| factor.name().to_owned()), value: chance.bonus() }
        } else {
            Edit::Stat { reach, name: chance.pick(&Stat::ALL).map_or_else(String::new, |(_, name)| (*name).to_owned()), value: chance.between(0, 300 * SCALE) }
        }
    }
}

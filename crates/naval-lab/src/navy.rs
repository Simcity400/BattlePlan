use crate::Lab;
use crate::conditions::{Conditions, block, definitions, field, word};
use crate::planes::{self, Ready};
use crate::wings;
use crate::wording::{Wording, lower};
use content_reader_layers::ResolvedLayers;
use content_reader_layers::parallel;
use content_reader_parser::tokens::Token;
use naval_loadout::admirals::{self, Admiral};
use naval_loadout::content::Content;
use naval_loadout::design::{self, compose, maker_bonuses};
use naval_loadout::history::{self, Date, School, Start, StartDesign, StartShip};
use naval_loadout::planes::{Drawing, Task};
use naval_setup::SCALE;
use naval_setup::catalogue::{Navy, Role};
use naval_setup::setup::{AirGroup, Boldness, Commander, Design, Doctrine, Group, Maker, Mission, Nation, RepairPriority, Side, TaskForce, Track};
use content_reader_script::equipment_stats::{BUILD_COST_IC_STAT, CARRIER_SIZE_STAT};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::{Arc, Mutex, PoisonError};

const TRAINED: i64 = 20_000;

pub(crate) const fn role(role: game_naval::targeting::Role) -> Role {
    use game_naval::targeting::Role as Held;
    match role {
        Held::Screen => Role::Screen,
        Held::Capital => Role::Capital,
        Held::Carrier => Role::Carrier,
        Held::Support => Role::Support,
        Held::Submarine => Role::Submarine,
        Held::Convoy => Role::Convoy,
    }
}

pub(crate) fn look(tag: &str, start: Option<&Start>) -> Vec<String> {
    let party = start.and_then(|start| start.ruling_party.as_deref());
    let bases = start.and_then(|start| start.cosmetic_tag.as_deref()).into_iter().chain([tag]);
    bases.flat_map(|base| party.map(|party| format!("{base}_{party}")).into_iter().chain([base.to_owned()])).collect()
}

pub(crate) fn bookmarks(layers: &ResolvedLayers) -> io::Result<Vec<Date>> {
    let mut dates: Vec<Date> = definitions(layers, "common/bookmarks/")?
        .iter()
        .filter(|root| root.keyword_is("bookmarks"))
        .flat_map(block)
        .filter_map(|bookmark| {
            let text = field(block(bookmark), "date").and_then(word)?;
            let mut parts = text.split('.');
            Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
        })
        .collect();
    dates.sort_unstable();
    dates.dedup_by_key(|(year, ..)| *year);
    Ok(dates)
}

pub(crate) struct Starts<'a> {
    layers: &'a ResolvedLayers,
    pub date: Date,
    held: Mutex<BTreeMap<String, Option<Arc<Start>>>>,
}

impl<'a> Starts<'a> {
    pub fn new(layers: &'a ResolvedLayers, date: Date) -> Self {
        Self { layers, date, held: Mutex::default() }
    }

    pub fn get(&self, tag: &str) -> io::Result<Option<Arc<Start>>> {
        if let Some(held) = self.held.lock().unwrap_or_else(PoisonError::into_inner).get(tag) {
            return Ok(held.clone());
        }
        let start = match history::read(self.layers, tag, self.date) {
            Ok(start) => Some(Arc::new(start)),
            Err(why) if why.kind() == io::ErrorKind::NotFound => None,
            Err(why) => return Err(why),
        };
        self.held.lock().unwrap_or_else(PoisonError::into_inner).insert(tag.to_owned(), start.clone());
        Ok(start)
    }

    pub fn fill(&self, tags: &[String]) -> io::Result<()> {
        parallel::map(tags, |tag| self.get(tag).map(|_| ())).into_iter().collect()
    }
}

pub(crate) struct Muster {
    pub nation: Nation,
    pub admirals: Vec<Commander>,
    pub commander: Commander,
    wings: Vec<(Option<String>, AirGroup)>,
    pub fleets: Vec<usize>,
    pub notes: Vec<String>,
}

impl Muster {
    pub fn role(&self, content: &Content, group: &Group) -> Option<Role> {
        design::unit(content, self.nation.designs.get(group.design)?).ok().map(|unit| role(unit.role))
    }

    pub fn cost(&self, content: &Content, force: &TaskForce) -> i64 {
        force
            .ships
            .iter()
            .filter_map(|group| {
                let made = compose(content, self.nation.designs.get(group.design)?, &[]).ok()?;
                Some(made.stats.get(BUILD_COST_IC_STAT)? / 1_000 * i64::from(group.count))
            })
            .sum()
    }

    pub fn side(&self, content: &Content, chosen: &[usize]) -> Side {
        let mut nation = Nation { forces: Vec::new(), designs: Vec::new(), planes: Vec::new(), ..self.nation.clone() };
        let mut moved: BTreeMap<usize, usize> = BTreeMap::new();
        let mut aboard: BTreeSet<&str> = BTreeSet::new();
        let (mut carriers, mut all) = (0, 0);
        for (at, force) in self.nation.forces.iter().enumerate() {
            let decks: u32 = force.ships.iter().filter(|group| self.role(content, group) == Some(Role::Carrier)).map(|group| group.count).sum();
            all += i64::from(decks);
            if !chosen.contains(&at) {
                continue;
            }
            carriers += i64::from(decks);
            let mut force = force.clone();
            for group in &mut force.ships {
                group.design = *moved.entry(group.design).or_insert_with(|| {
                    nation.designs.push(self.nation.designs[group.design].clone());
                    nation.designs.len() - 1
                });
            }
            nation.forces.push(force);
        }
        for &at in chosen {
            aboard.extend(self.nation.forces.get(at).into_iter().flat_map(|force| &force.ships).flat_map(|group| &group.names).map(String::as_str));
        }
        for (ship, group) in &self.wings {
            let share = match ship {
                Some(ship) if aboard.contains(ship.as_str()) => group.planes,
                Some(_) => 0,
                None => i32::try_from(i64::from(group.planes) * carriers / all.max(1)).unwrap_or(0),
            };
            if share == 0 {
                continue;
            }
            let same = |held: &AirGroup| AirGroup { planes: 0, ..held.clone() } == AirGroup { planes: 0, ..group.clone() };
            match nation.planes.iter_mut().find(|held| same(held)) {
                Some(held) => held.planes += share,
                None => nation.planes.push(AirGroup { planes: share, ..group.clone() }),
            }
        }
        Side { nations: vec![nation], commander: self.commander.clone(), admirals: self.admirals.clone(), ..Side::default() }
    }
}

pub(crate) struct Quarters<'a> {
    starts: &'a ResolvedLayers,
    pub content: &'a Content,
    wording: Arc<Wording>,
    conditions: Arc<Conditions>,
    ready: Arc<Ready>,
    admirals: Arc<BTreeMap<String, Admiral>>,
}

impl<'a> Quarters<'a> {
    pub fn open(layers: &ResolvedLayers, starts: &'a ResolvedLayers, content: &'a Content) -> io::Result<Self> {
        Ok(Self {
            starts,
            content,
            wording: Wording::shared(layers)?,
            conditions: Conditions::shared(layers)?,
            ready: Ready::shared(layers, content)?,
            admirals: Self::roster(layers)?,
        })
    }

    pub fn roster(layers: &ResolvedLayers) -> io::Result<Arc<BTreeMap<String, Admiral>>> {
        layers.retained_product("naval lab admirals", 1, b"", admirals::read)
    }

    pub fn country(&self, start: &Start) -> String {
        let keys = look(&start.tag, Some(start));
        self.wording.first(keys.iter().map(String::as_str)).unwrap_or_else(|| start.tag.clone())
    }

    fn named(&self, key: &str) -> String {
        self.wording.name(key)
    }

    fn converted(&self, made: &StartDesign) -> Design {
        Design {
            name: self.named(&made.name),
            hull: made.hull.to_ascii_lowercase(),
            modules: made.modules.iter().map(|(slot, module)| (slot.clone(), module.to_ascii_lowercase())).filter(|(_, module)| module != "empty").collect(),
            upgrades: made.upgrades.iter().map(|(upgrade, &level)| (upgrade.to_ascii_lowercase(), level)).filter(|(_, level)| *level > 0).collect(),
            maker: made.maker.as_ref().map(|maker| Maker { organisation: maker.clone(), traits: BTreeSet::new() }),
            built_as: None,
            apart: BTreeMap::new(),
            drawn: Vec::new(),
        }
    }

    fn design(&self, starts: &Starts<'_>, start: &Start, ship: &StartShip, notes: &mut BTreeSet<String>) -> io::Result<Option<Design>> {
        if let Some(name) = &ship.design {
            if ship.designer != start.tag
                && let Some(other) = starts.get(&ship.designer)?
                && let Some(made) = other.design(&ship.hull, name)
            {
                return Ok(Some(self.converted(made)));
            }
            if let Some(made) = start.design(&ship.hull, name) {
                return Ok(Some(self.converted(made)));
            }
        }
        let Some(hull) = self.content.equipment.named(&ship.hull) else {
            notes.insert(format!("{} has the hull {}, which is not in these files, so it is left out", ship.name, ship.hull));
            return Ok(None);
        };
        let standard = self.named(&lower(&hull.name));
        let name = ship.design.as_deref().map_or_else(|| standard.clone(), |name| self.named(name));
        if ship.design.is_some() {
            notes.insert(format!("These files hold no {name} design for the {standard} hull, so its ships use the standard one"));
        }
        match planes::default_modules(self.content, hull) {
            Ok(modules) => Ok(Some(Design { name, hull: lower(&hull.name), modules, upgrades: BTreeMap::new(), maker: None, built_as: None, apart: BTreeMap::new(), drawn: Vec::new() })),
            Err(why) => {
                notes.insert(format!("{name}: {why}"));
                Ok(None)
            }
        }
    }

    fn doctrine(&self, school: &School, notes: &mut BTreeSet<String>) -> Doctrine {
        let mut doctrine = Doctrine { grand: Some(school.grand.to_ascii_lowercase()), tracks: BTreeMap::new() };
        let standard = self.content.defines.fixed5("NDoctrines", "DEFAULT_REWARD_MASTERY").ok();
        for name in school.subdoctrines.values() {
            let Some(held) = self.content.doctrines.tactic_sources.sub.get(&Token::c_str(name.as_bytes())) else { continue };
            let Some(Token::Name(track)) = held.tracks.first() else { continue };
            let mastery = school.mastery.get(name).copied().unwrap_or(0);
            let (mut needed, mut rewards) = (0_i64, 0_u8);
            for reward in &held.rewards {
                let Some(step) = (if reward.mastery == 0 { standard } else { Some(reward.mastery) }) else {
                    notes.insert("The game's standard mastery for a doctrine reward could not be read".into());
                    break;
                };
                needed += step;
                if needed > mastery {
                    break;
                }
                rewards += 1;
            }
            doctrine.tracks.insert(lower(track), Track { subdoctrine: name.to_ascii_lowercase(), rewards });
        }
        doctrine
    }

    pub fn commander(&self, admiral: &Admiral) -> Commander {
        Commander {
            token: Some(admiral.token.clone()),
            name: self.wording.text(&admiral.name).unwrap_or_else(|| admiral.name.clone()),
            portrait: admiral.portrait.as_ref().map(|name| {
                dataset::art::portrait(u32::from(!name.starts_with("GFX_")), name, "").handle.to_string()
            }),
            level: admiral.skill,
            experience: 0,
            fleet_ships: 0,
            fleet_task_forces: 0,
            rests: 0,
            attack: admiral.attack,
            defence: admiral.defense,
            maneuvering: admiral.maneuvering,
            coordination: admiral.coordination,
            traits: admiral.traits.iter().map(|held| held.to_ascii_lowercase()).collect(),
        }
    }

    fn wings(&self, starts: &Starts<'_>, start: &Start, nation: &Nation, notes: &mut BTreeSet<String>) -> io::Result<Vec<(Option<String>, AirGroup)>> {
        let increment = i64::from(self.content.defines.int32("NAir", "CARRIER_SIZE_STAT_INCREMENT")?);
        let mut room = 0;
        let mut names: BTreeSet<&str> = BTreeSet::new();
        for group in nation.forces.iter().flat_map(|force| &force.ships) {
            let held = &nation.designs[group.design];
            if design::unit(self.content, held).is_ok_and(|unit| role(unit.role) == Role::Carrier)
                && let Ok(made) = compose(self.content, held, &[])
            {
                room += made.stats.get(CARRIER_SIZE_STAT).copied().unwrap_or(0) / SCALE * increment * i64::from(group.count);
                names.extend(group.names.iter().map(String::as_str));
            }
        }
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let missing = match wings::read(self.starts, &self.conditions, &start.tag, starts.date)? {
            Ok(flights) => {
                let mut held = Vec::new();
                for flight in flights.iter().filter(|flight| names.contains(flight.base.as_str())) {
                    let designs = if flight.owner == start.tag { None } else { starts.get(&flight.owner)? };
                    let made = flight.design.as_ref().and_then(|name| designs.as_deref().unwrap_or(start).design(&flight.equipment, name));
                    let name = flight.design.as_ref().map(|name| self.named(name));
                    let built = match made {
                        Some(made) => {
                            let made = self.converted(made);
                            maker_bonuses(self.content, &made).and_then(|designer| planes::group(self.content, &made.name, &Drawing { key: &flight.equipment, modules: &made.modules, upgrades: &made.upgrades, bonuses: &[], designer: &designer }))
                        }
                        None => match self.ready.planes.iter().find(|(_, _, plane)| plane.item.key == flight.equipment) {
                            Some((_, _, plane)) => Ok(plane.group.clone()),
                            None => {
                                let modules = self.content.equipment.named(&flight.equipment).map(|held| planes::default_modules(self.content, held)).transpose();
                                modules.and_then(|modules| planes::group(self.content, &self.named(&flight.equipment), &Drawing { key: &flight.equipment, modules: &modules.unwrap_or_default(), upgrades: &BTreeMap::new(), bonuses: &[], designer: &[] }))
                            }
                        },
                    };
                    match built {
                        Ok(built) => held.push((Some(flight.base.clone()), AirGroup { planes: flight.planes, name: name.unwrap_or(built.name), carrier: true, ..built })),
                        Err(why) => {
                            notes.insert(format!("{} on {}: {why}", flight.equipment, flight.base));
                        }
                    }
                }
                if !held.is_empty() {
                    return Ok(held);
                }
                "its air order of battle puts none aboard"
            }
            Err(why) => why,
        };
        let best = |task: Task| {
            self.ready
                .planes
                .iter()
                .filter(|(held, technology, plane)| *held == task && plane.group.carrier && technology.as_ref().is_some_and(|key| nation.technologies.contains(key)))
                .max_by_key(|(_, _, plane)| plane.year)
        };
        let mut held = Vec::new();
        let half = i32::try_from(room / 2).unwrap_or(0);
        for (_, _, plane) in [best(Task::Fighter), best(Task::NavalBomber)].into_iter().flatten() {
            held.push((None, AirGroup { planes: half, ..plane.group.clone() }));
        }
        notes.insert(if held.is_empty() {
            format!("Its carriers have no planes: {missing}, and it has researched no carrier plane")
        } else {
            format!("Its carriers are filled with its newest carrier planes: {missing}")
        });
        Ok(held)
    }

    pub fn muster(&self, starts: &Starts<'_>, start: &Start) -> io::Result<Muster> {
        let mut notes: BTreeSet<String> = start.skipped.iter().filter(|note| !note.ends_with("which holds nothing this reads")).cloned().collect();
        let (naval, others): (Vec<&School>, Vec<&School>) = start.doctrines.iter().partition(|school| school.naval);
        let mut nation = Nation {
            tag: start.tag.clone(),
            technologies: start.technologies.clone(),
            doctrine: naval.first().map(|school| self.doctrine(school, &mut notes)).unwrap_or_default(),
            other_doctrines: others.into_iter().map(|school| self.doctrine(school, &mut notes)).collect(),
            ideas: start.ideas.iter().cloned().collect(),
            bonuses: start.bonuses.clone(),
            targets: BTreeMap::new(),
            designs: Vec::new(),
            forces: Vec::new(),
            planes: Vec::new(),
            headquarters: Vec::new(),
            convoys: Vec::new(),
        };
        let mut fleets = Vec::new();
        let mut made: Vec<Design> = Vec::new();
        let forces = start.fleets.iter().enumerate().flat_map(|(fleet, held)| held.forces.iter().map(move |force| (fleet, force)));
        for (fleet, force) in forces.filter(|(_, force)| !force.ships.is_empty()) {
            let mut groups: Vec<Group> = Vec::new();
            for ship in &force.ships {
                let Some(design) = self.design(starts, start, ship, &mut notes)? else { continue };
                let at = made.iter().position(|held| *held == design).unwrap_or_else(|| {
                    nation.designs.push(Design { name: nation.unused_name(&design.name), ..design.clone() });
                    made.push(design);
                    made.len() - 1
                });
                let (name, experience) = (self.named(&ship.name), ship.experience.unwrap_or(TRAINED));
                match groups.iter_mut().find(|held| held.design == at && held.experience == experience && held.pride == ship.pride) {
                    Some(held) => {
                        held.count += 1;
                        held.names.push(name);
                    }
                    None => groups.push(Group { design: at, count: 1, strength: SCALE, organisation: SCALE, crew: SCALE, experience, names: vec![name], damage: BTreeMap::new(), pride: ship.pride, medals: BTreeSet::new(), harm: None }),
                }
            }
            if !groups.is_empty() {
                fleets.push(fleet);
                nation.forces.push(TaskForce {
                    name: self.named(&force.name),
                    mission: Mission::default(),
                    risk: Boldness::default(),
                    stance: 2,
                    fuel: SCALE,
                    supply: SCALE,
                    arrives: 0,
                    admiral: None,
                    lines_up: None,
                    leaving: false,
                    ordered_out: None,
                    identity: None,
                    repair: RepairPriority::default(),
                    efficiency: SCALE,
                    ships: groups,
                });
            }
        }
        let unstated = start.ships().filter(|ship| ship.experience.is_none()).count();
        if unstated > 0 {
            notes.insert(format!("{unstated} of its ships state no experience, so they are set to trained"));
        }
        let wings = self.wings(starts, start, &nation, &mut notes)?;
        let mut leaders: Vec<&Admiral> = start.admirals.iter().filter_map(|token| self.admirals.get(token)).chain(&start.created_admirals).collect();
        leaders.sort_by_key(|admiral| {
            let skills = admiral.attack + admiral.defense + admiral.maneuvering + admiral.coordination;
            (!admiral.conditions.is_empty(), -admiral.skill, -skills, admiral.token.clone())
        });
        if leaders.is_empty() {
            notes.insert("It starts with no admiral".into());
        }
        let admirals: Vec<Commander> = leaders.into_iter().map(|admiral| self.commander(admiral)).collect();
        let commander = admirals.first().cloned().unwrap_or_default();
        Ok(Muster { nation, admirals, commander, wings, fleets, notes: notes.into_iter().collect() })
    }
}

impl Lab {
    pub fn navy(&self, tag: &str, year: i32) -> io::Result<Navy> {
        self.reading(|| {
            let missing = || io::Error::new(io::ErrorKind::NotFound, "The mods of this recording are not installed, so its starting navies cannot be read");
            let layers = self.starts.as_ref().ok_or_else(missing)?;
            let date = bookmarks(layers)?.into_iter().find(|(held, ..)| i32::from(*held) == year);
            let date = date.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("The game has no start in {year}")))?;
            let quarters = Quarters::open(&self.layers, layers, &self.content)?;
            let starts = Starts::new(layers, date);
            let start = starts.get(tag)?.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{tag} has no starting history")))?;
            let muster = quarters.muster(&starts, &start)?;
            let every: Vec<usize> = (0..muster.nation.forces.len()).collect();
            Ok(Navy { tag: tag.to_owned(), year, side: muster.side(&self.content, &every), admirals: muster.admirals, notes: muster.notes })
        })
    }
}

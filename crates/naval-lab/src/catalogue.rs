use crate::Lab;
use crate::conditions::{Conditions, block, definitions, field, word, words};
use crate::enemies;
use crate::navy::{self, Quarters, Starts, bookmarks, look, role};
use crate::planes::{Ready, allowed_modules, default_modules};
use crate::research::Tree;
use crate::wording::{Wording, lower};
use content_reader_key_names::equipment::{Equipment, UpgradeCurrency, category_families};
use content_reader_layers::parallel;
use content_reader_military::doctrines::Benefits;
use content_reader_military::mio_traits::{TraitName, is_production_stat};
use content_reader_parser::parser::{Item, c_string};
use content_reader_parser::tokens::Token;
use content_reader_script::equipment_stats::category_mask;
use content_reader_script::modifiers::EquipmentBonus;
use dataset::art;
use game_naval::factors::{Factor, Factors};
use naval_loadout::content::{Content, gathered};
use naval_loadout::design;
use naval_setup::SCALE;
use naval_setup::catalogue::{
    Ace, Catalogue, Country, Designer, GrandDoctrine, Hull, Kind, Line, Module, Named, Role, Slot, Spirit, Subdoctrine, Technology, Upgrade,
};
use naval_setup::setup::{Design, OWN_BONUSES};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Arc;

const ORGANISATIONS: &str = "Arms Against Tyranny";

struct Shelves<'a> {
    content: &'a Content,
    wording: &'a Wording,
    conditions: &'a Conditions,
    tree: &'a Tree,
    naval: BTreeSet<String>,
    hulls: Vec<usize>,
}

fn sprite(name: &[u8]) -> Option<String> {
    let name = String::from_utf8_lossy(c_string(name)).into_owned();
    (!name.is_empty()).then(|| art::sprite(&name, "").handle.to_string())
}

fn key(token: &Token) -> Option<String> {
    match token {
        Token::Name(name) => Some(lower(name)),
        Token::Rejected => None,
    }
}

impl Shelves<'_> {
    fn benefits(&self, benefits: &Benefits) -> Vec<Line> {
        let mut lines = self.wording.modifiers(&benefits.modifiers);
        lines.extend(self.wording.units(&benefits.units, &self.naval));
        lines.extend(benefits.equipment.iter().flat_map(|bonus| self.fitted(bonus)));
        lines
    }

    fn fitted(&self, bonus: &EquipmentBonus) -> Vec<Line> {
        let name = bonus.equipment.to_ascii_lowercase();
        if !self.afloat(&name) {
            return Vec::new();
        }
        let who = self.wording.name(&name);
        let lines = bonus.values.iter().filter_map(|value| self.wording.bonus(&value.name, value.value));
        lines.map(|line| Line { label: format!("{who}: {}", line.label), ..line }).collect()
    }

    fn afloat(&self, name: &str) -> bool {
        let held = &self.content.equipment;
        self.hulls.iter().any(|&at| held.selected(&self.content.groups, name.as_bytes(), at) == Ok(true))
    }

    fn countries(&self, starts: &[Starts<'_>], notes: &mut Vec<String>) -> io::Result<Vec<Country>> {
        let mut countries = Vec::new();
        let mut nameless = Vec::new();
        for tag in &self.conditions.tags {
            let start = starts.first().map(|starts| starts.get(tag)).transpose()?.flatten();
            let keys = look(tag, start.as_deref());
            match self.wording.first(keys.iter().map(String::as_str)) {
                Some(name) => {
                    let flown: Vec<String> = keys.into_iter().chain(self.conditions.ideologies.iter().map(|ideology| format!("{tag}_{ideology}"))).collect();
                    countries.push(Country { tag: tag.clone(), name, flag: Some(art::flag(&flown, "").handle.to_string()) });
                }
                None => nameless.push(tag.as_str()),
            }
        }
        if !nameless.is_empty() {
            notes.push(format!("These countries have no name in these files, so they are not listed: {}", nameless.join(", ")));
        }
        Ok(countries)
    }

    fn hulls(&self, held: &BTreeSet<String>, notes: &mut Vec<String>) -> Result<Vec<Hull>, String> {
        let (content, families) = (self.content, category_families()?);
        let mut hulls = Vec::new();
        for equipment in content.equipment.equipment.iter().filter(|held| !held.is_archetype) {
            let hull = lower(&equipment.name);
            if content.equipment.category(equipment) & families.naval == 0 || design::is_convoy(content, equipment)? {
                continue;
            }
            if !self.tree.open(&hull) {
                if !self.tree.unlocked(&hull) && !equipment.module_slots.is_empty() {
                    notes.push(format!("{} is left out: nothing in these files unlocks it", self.wording.name(&hull)));
                }
                continue;
            }
            if !self.tree.reached(&hull, held) {
                notes.push(format!("{} is left out: it cannot be researched and no country starts with it", self.wording.name(&hull)));
                continue;
            }
            let (technology, year) = self.tree.source(&hull);
            let name = self.wording.name(&hull);
            let modules = default_modules(content, equipment)?;
            let default = Design { name: name.clone(), hull: hull.clone(), modules, upgrades: BTreeMap::new(), maker: None, built_as: None, apart: BTreeMap::new(), drawn: Vec::new() };
            let unit = match design::unit(content, &default) {
                Ok(unit) => unit,
                Err(why) => {
                    notes.push(format!("{name} is left out: {why}"));
                    continue;
                }
            };
            let (role, classes) = (role(unit.role), design::classes(content, equipment));
            let slots = equipment
                .module_slots
                .iter()
                .enumerate()
                .map(|(at, slot)| {
                    let slot = String::from_utf8_lossy(slot).into_owned();
                    let mut modules = allowed_modules(content, equipment, at);
                    modules.retain(|module| {
                        self.tree.open(module)
                            && content.equipment.module_conditions(module).is_none_or(|held| {
                                self.conditions.countries(&held.allowed).is_some()
                                    && self.conditions.countries(held.limit.as_deref().unwrap_or_default()).is_some()
                            })
                    });
                    Slot {
                        name: self.wording.name(&format!("EQ_MOD_SLOT_{slot}_TITLE")),
                        required: equipment.module_slot_rules.get(at).is_some_and(|rule| rule.required),
                        modules,
                        key: slot,
                    }
                })
                .collect();
            let capital = matches!(role, Role::Capital | Role::Carrier);
            let icon = art::hull(&hull, technology.as_deref(), None, capital, "").handle.to_string();
            hulls.push(Hull {
                item: self.wording.named(&hull, Some(name), Vec::new(), Some(icon)),
                role,
                year,
                technology,
                slots,
                upgrades: equipment.upgrades.iter().map(|upgrade| lower(upgrade)).collect(),
                crew: i64::from(design::crew(content, &default)),
                archetype: equipment.archetype.and_then(|at| content.equipment.equipment.get(at)).map(|held| lower(&held.name)),
                parts: unit.parts.clone(),
                classes: classes.iter().map(|unit| self.wording.named(&unit.key, None, Vec::new(), None)).collect(),
                kinds: classes.iter().map(|unit| Kind { key: unit.key.clone(), role: navy::role(unit.role), needs: unit.needs_modules.clone(), priority: unit.priority }).collect(),
                default,
            });
        }
        hulls.sort_by_key(|hull| (hull.role, hull.year, hull.item.key.clone()));
        Ok(hulls)
    }

    fn known(&self) -> BTreeSet<String> {
        let doctrines = &self.content.doctrines.tactic_sources;
        let mut known: BTreeSet<String> = self.tree.technologies.keys().cloned().collect();
        known.extend(doctrines.grand_order.iter().chain(&doctrines.sub_order).filter_map(key));
        known.extend(self.content.ideas.tokens().0.map(str::to_ascii_lowercase));
        known.extend(self.content.dynamics.definitions.keys().map(|name| name.to_ascii_lowercase()));
        known.extend(self.content.officials.iter().map(|held| held.role.idea_token.to_ascii_lowercase()));
        known.extend(self.content.leaders.traits.iter().map(|held| held.name.to_ascii_lowercase()));
        known.extend(self.content.medals.keys().chain(self.content.aces.keys()).map(|name| name.to_ascii_lowercase()));
        known
    }

    fn modules(&self, hulls: &[Hull], notes: &mut Vec<String>) -> BTreeMap<String, Module> {
        let fitted = hulls.iter().flat_map(|hull| hull.slots.iter().flat_map(|slot| &slot.modules).chain(hull.default.modules.values()));
        let mut modules = BTreeMap::new();
        for module in fitted.collect::<BTreeSet<_>>() {
            let Some(design) = self.content.equipment.module_design(module) else {
                notes.push(format!("The module {module} is not in these files"));
                continue;
            };
            let detail = self.content.equipment.module_stats(module).map(|group| self.wording.stats(group)).unwrap_or_default();
            let (technology, year) = self.tree.source(module);
            let gfx = String::from_utf8_lossy(&design.gfx).into_owned();
            let icon = art::module(module, (!gfx.is_empty()).then_some(gfx.as_str()), "").handle.to_string();
            let category = lower(&design.category);
            modules.insert(module.clone(), Module {
                item: self.wording.named(module, None, detail, Some(icon)),
                category: self.wording.text(&format!("EQ_MOD_CAT_{category}_TITLE")).unwrap_or(category),
                year,
                technology,
                parts: self.content.units.module_parts.get(module).cloned().unwrap_or_default(),
                makes_capital: design::makes_capital(self.content, module),
            });
        }
        modules
    }

    fn upgrades(&self, hulls: &[Hull], notes: &mut Vec<String>) -> BTreeMap<String, Upgrade> {
        let mut upgrades = BTreeMap::new();
        for upgrade in hulls.iter().flat_map(|hull| &hull.upgrades).collect::<BTreeSet<_>>() {
            let database = &self.content.equipment;
            let (Some(design), Some(stats)) = (database.upgrade_design(upgrade), database.upgrade_stats(upgrade)) else {
                notes.push(format!("The upgrade {upgrade} is not in these files"));
                continue;
            };
            if design.currency == UpgradeCurrency::Naval {
                upgrades.insert(upgrade.clone(), Upgrade {
                    item: self.wording.named(upgrade, None, self.wording.stats(stats), Some(art::sprite(&format!("GFX_{upgrade}"), "").handle.to_string())),
                    most: design.max_level.unwrap_or(0),
                });
            }
        }
        upgrades
    }

    fn trait_lines(&self, held: &TraitName) -> Vec<Line> {
        held.bonuses.iter().filter(|bonus| !is_production_stat(&bonus.name)).filter_map(|bonus| self.wording.bonus(&bonus.name, bonus.value)).collect()
    }

    fn designers(&self, raw: &[Item], hulls: &[Hull], notes: &mut Vec<String>) -> Vec<Designer> {
        let bodies: BTreeMap<&str, &[Item]> = raw.iter().rev().filter_map(|item| Some((item.key_str().ok()?, block(item)))).collect();
        let archetypes: BTreeMap<String, u64> = hulls
            .iter()
            .filter_map(|hull| self.content.equipment.named(&hull.item.key)?.archetype)
            .map(|at| &self.content.equipment.equipment[at])
            .map(|held| (lower(&held.name), self.content.equipment.category(held)))
            .collect();
        let mut designers = Vec::new();
        for (&token, &body) in &bodies {
            let mut allowed = field(body, "allowed");
            let mut from = field(body, "include").and_then(word);
            let mut seen = BTreeSet::new();
            while let (None, Some(parent)) = (allowed, &from) {
                let Some(body) = bodies.get(parent.as_str()).filter(|_| seen.insert(parent.clone())) else { break };
                allowed = field(body, "allowed");
                from = field(body, "include").and_then(word);
            }
            let Some(countries) = self.conditions.countries(allowed.map(block).unwrap_or_default()) else { continue };
            let tree = match self.content.organisations.tree(token) {
                Ok(Some(tree)) => tree,
                Ok(None) => continue,
                Err(why) => {
                    notes.push(format!("Designers could not be read: {why}"));
                    break;
                }
            };
            let covered = match self.content.groups.expand(tree.equipment_types) {
                Ok(covered) => covered,
                Err(why) => {
                    notes.push(format!("What {token} designs could not be read: {why}"));
                    continue;
                }
            };
            let kinds = covered.iter().fold(0, |mask, name| mask | category_mask(name).ok().flatten().unwrap_or(0));
            let built: Vec<String> = archetypes
                .iter()
                .filter(|(name, category)| *category & kinds != 0 || covered.iter().any(|held| held.eq_ignore_ascii_case(name.as_bytes())))
                .map(|(name, _)| name.clone())
                .collect();
            if built.is_empty() {
                continue;
            }
            let traits: Vec<Named> = tree
                .traits
                .iter()
                .filter_map(|held| {
                    let detail = self.trait_lines(held);
                    let name = self.wording.first([held.name.as_str(), held.token.as_str()]);
                    (!detail.is_empty()).then(|| self.wording.named(&held.token, name, detail, sprite(held.icon.as_bytes())))
                })
                .collect();
            let detail = tree.initial.map(|held| self.trait_lines(held)).unwrap_or_default();
            if !traits.is_empty() || !detail.is_empty() {
                let icon = tree.icon.and_then(|icon| sprite(icon.as_bytes()));
                let name = field(body, "name").and_then(word).and_then(|name| self.wording.text(&name));
                designers.push(Designer { item: self.wording.named(token, name, detail, icon), countries, hulls: built, traits });
            }
        }
        designers
    }

    fn technologies(&self, gear: &BTreeMap<String, String>, notes: &mut Vec<String>) -> Vec<Technology> {
        let Some(catalog) = &self.content.doctrines.technologies else {
            notes.push("What technologies do could not be read".into());
            return Vec::new();
        };
        notes.extend(catalog.refusal.iter().chain(&catalog.effect_refusal).cloned());
        let projects = self.wording.first(["SPECIAL_PROJECTS", "SPECIAL_PROJECT"]).unwrap_or_else(|| "Special Projects".into());
        let mut technologies = Vec::new();
        for (key, research) in self.tree.technologies.iter().filter(|(key, _)| self.tree.researchable(key)) {
            let definition = catalog.get(key.as_bytes()).ok().flatten();
            let modifiers = definition.map(|held| &held.modifiers);
            let mut detail = modifiers.map(|held| self.wording.modifiers(held)).unwrap_or_default();
            let units = definition.map(|held| self.wording.units(&held.unit_bonus, &self.naval)).unwrap_or_default();
            let unlocks: Vec<Line> = research
                .unlocks
                .iter()
                .filter_map(|unlocked| gear.get(unlocked))
                .map(|name| Line { label: "Unlocks".into(), value: name.clone(), good: Some(true) })
                .collect();
            if modifiers.is_none_or(|held| gathered(held) == Factors::default()) && units.is_empty() && unlocks.is_empty() {
                continue;
            }
            let equipment = research.unlocks.iter().find_map(|unlocked| self.wording.text(unlocked));
            let plain = key.strip_suffix("_tech").unwrap_or(key);
            let name = self.wording.first([key.as_str(), plain]).or(equipment);
            let icon = if research.project { format!("GFX_{key}") } else { format!("GFX_{key}_medium") };
            let icon = art::sprite(&icon, "").handle.to_string();
            detail.extend(units);
            detail.extend(unlocks);
            technologies.push(Technology {
                item: self.wording.named(key, name, detail, Some(icon)),
                year: research.year,
                folder: if research.project { projects.clone() } else { self.wording.name(&research.folder) },
                after: research.after.iter().cloned().collect(),
                every: research.project,
            });
        }
        let listed: BTreeSet<String> = technologies.iter().map(|held| held.item.key.clone()).collect();
        for technology in &mut technologies {
            technology.after.retain(|key| listed.contains(key));
        }
        technologies.sort_by_key(|held| (held.folder.clone(), held.year, held.item.key.clone()));
        technologies
    }

    fn doctrines(&self, catalogue: &mut Catalogue) {
        let database = &self.content.doctrines;
        let sources = &database.tactic_sources;
        catalogue.notes.extend([&sources.grand_unread, &sources.sub_unread, &sources.tracks_unread].into_iter().flatten().cloned());
        let named = |kind: u8, token: &str, detail: Vec<Line>| {
            let name = database.name(kind, token.as_bytes()).ok().flatten().map(|name| String::from_utf8_lossy(c_string(&name.value)).into_owned());
            let icon = database.presentation(kind, token.as_bytes()).ok().flatten().and_then(|held| sprite(&held.icon));
            self.wording.named(token, name.and_then(|name| self.wording.text(&name)), detail, icon)
        };
        let naval = |held: &[u8]| held.eq_ignore_ascii_case(b"navy");
        let offered = |items: &[Item]| self.conditions.holds(items, None) != Some(false);
        let mut tracks: Vec<String> = Vec::new();
        for token in &sources.grand_order {
            let (Some(name), Some(held)) = (key(token), sources.grand.get(token)) else { continue };
            if !naval(&held.xp_type) || !offered(&held.available) || catalogue.grand_doctrines.iter().any(|known| known.item.key == name) {
                continue;
            }
            let own: Vec<String> = held.tracks.iter().filter_map(key).collect();
            let mut detail = self.benefits(&held.benefits);
            for (track, (_, milestone)) in own.iter().zip(&held.milestone_benefits) {
                let track = named(2, track, Vec::new()).name;
                detail.extend(self.benefits(milestone).into_iter().map(|line| Line { label: format!("{track} mastered: {}", line.label), ..line }));
            }
            tracks.extend(own.iter().filter(|track| !tracks.contains(track)).cloned().collect::<Vec<_>>());
            catalogue.grand_doctrines.push(GrandDoctrine { item: named(0, &name, detail), tracks: own, cost: held.xp_cost });
        }
        for token in &sources.sub_order {
            let (Some(name), Some(held)) = (key(token), sources.sub.get(token)) else { continue };
            let Some(track) = held.tracks.iter().filter_map(key).find(|track| tracks.contains(track)) else { continue };
            if !naval(&held.xp_type) || !offered(&held.available) || catalogue.subdoctrines.iter().any(|known| known.item.key == name) {
                continue;
            }
            let rewards = held
                .rewards
                .iter()
                .map(|reward| {
                    let token = lower(&reward.token);
                    let text = self.wording.first([format!("{name}_{token}").as_str(), token.as_str()]);
                    self.wording.named(&token, text, self.benefits(&reward.benefits), None)
                })
                .collect();
            catalogue.subdoctrines.push(Subdoctrine { item: named(1, &name, self.benefits(&held.benefits)), track, cost: held.xp_cost, rewards });
        }
        catalogue.tracks = tracks.iter().map(|track| named(2, track, Vec::new())).collect();
    }

    fn spirits(&self, raw: &[Item], notes: &mut Vec<String>) -> Vec<Spirit> {
        let ideas = &self.content.ideas;
        let mut allowed: BTreeMap<String, &[Item]> = BTreeMap::new();
        for idea in raw.iter().filter(|root| root.keyword_is("ideas")).flat_map(block).flat_map(block) {
            if let (Some(token), Some(held)) = (idea.keyword(), field(block(idea), "allowed")) {
                allowed.entry(lower(&token.folded())).or_insert(block(held));
            }
        }
        let (tokens, gap) = ideas.tokens();
        notes.extend(gap.map(|gap| format!("Some spirits could not be read: {gap}")));
        let mut spirits = Vec::new();
        for token in tokens {
            let Ok(Some(idea)) = ideas.idea(token) else { continue };
            if idea.designer && self.conditions.owns(ORGANISATIONS) {
                continue;
            }
            let Some(detail) = self.spirit(token) else { continue };
            let category = ideas.tags.resolve(&idea.group).ok().flatten();
            let kind = category.and_then(|held| held.kind.as_deref()).unwrap_or_default();
            let cost = if kind == "navy_spirit" { idea.cost.or_else(|| category.and_then(|held| held.cost)).unwrap_or(0.0) } else { 0.0 };
            let limits = allowed.get(&token.to_ascii_lowercase()).copied().unwrap_or_default();
            let mut countries = self.conditions.countries(limits).unwrap_or_default();
            if countries.is_empty()
                && kind != "navy_spirit"
                && let Some((tag, _)) = token.split_once('_')
                && self.conditions.tags.iter().any(|held| held == tag)
            {
                countries.push(tag.to_owned());
            }
            let name = self.wording.first([idea.name.as_deref().unwrap_or(token), token]);
            let icon = art::first_sprite(&idea.sprite_candidates(None), "").handle.to_string();
            spirits.push(Spirit {
                item: self.wording.named(token, name, detail, Some(icon)),
                slot: idea.group.clone(),
                cost: (cost * SCALE as f64) as i64,
                countries,
            });
        }
        for held in self.content.officials.iter() {
            let (role, token) = (&held.role, held.role.idea_token.as_str());
            let Some(detail) = self.spirit(token) else { continue };
            let icon = held.portrait.as_deref().filter(|name| name.starts_with("GFX_")).map(|name| art::sprite(name, "").handle.to_string());
            let home = role.character.split_once('_').map(|(tag, _)| tag.to_owned()).filter(|tag| self.conditions.tags.contains(tag));
            spirits.push(Spirit {
                item: self.wording.named(token, self.wording.first([role.character.as_str(), token]), detail, icon),
                slot: role.slot.clone(),
                cost: 0,
                countries: home.into_iter().collect(),
            });
        }
        spirits
    }

    fn spirit(&self, token: &str) -> Option<Vec<Line>> {
        let held = self.content.officials.spirit(&self.content.ideas, token)?;
        let fitted: Vec<Line> = held.equipment.iter().flat_map(|bonus| self.fitted(bonus)).collect();
        let naval = !fitted.is_empty() || !held.targeted.is_empty() || held.modifiers.iter().any(|block| gathered(block) != Factors::default());
        naval.then(|| {
            let own = held.modifiers.into_iter().flat_map(|block| self.wording.modifiers(block));
            let against = held.targeted.into_iter().flat_map(|targeted| self.wording.against(targeted));
            own.chain(against).chain(fitted).collect()
        })
    }

    fn adjusted(&self, who: Option<&str>, attack: i64, defence: i64, movement: i64) -> Vec<Line> {
        [("STAT_ADJUSTER_ATTACK", attack), ("STAT_ADJUSTER_DEFENCE", defence), ("STAT_ADJUSTER_MOVEMENT", movement)]
            .into_iter()
            .filter(|(_, value)| *value != 0)
            .map(|(label, value)| {
                let label = self.wording.name(label);
                self.wording.percent(&who.map_or_else(|| label.clone(), |who| format!("{who}: {label}")), value)
            })
            .collect()
    }

    fn parts(&self) -> Vec<Named> {
        let parts = self.content.units.parts.iter();
        parts
            .map(|(key, part)| {
                let mut detail = self.wording.penalties(&part.penalties);
                detail.extend(self.wording.modifiers(&part.modifiers));
                self.wording.named(key, None, detail, None)
            })
            .collect()
    }

    fn terrains(&self) -> Vec<Named> {
        let mut terrains = Vec::new();
        for category in self.content.terrain.categories.iter().filter(|category| category.naval) {
            let token = lower(&category.name);
            let common = &category.common_adjuster;
            let mut detail = self.wording.modifiers(&category.modifiers);
            detail.extend(self.adjusted(None, common.attack, common.defence, common.movement));
            for ((class, extra), held) in category.classes.iter().zip(&category.class_adjusters) {
                let class = lower(class);
                if !self.naval.contains(&class) {
                    continue;
                }
                let who = self.wording.name(&class);
                detail.extend(self.adjusted(Some(&who), held.attack, held.defence, held.movement));
                detail.extend(self.wording.modifiers(extra).into_iter().map(|line| Line { label: format!("{who}: {}", line.label), ..line }));
            }
            let icon = art::sprite(&format!("GFX_adjuster_{token}_bg"), "").handle.to_string();
            terrains.push(self.wording.named(&token, None, detail, Some(icon)));
        }
        terrains
    }

    fn medals(&self) -> Vec<Named> {
        let medals = self.content.medals.iter().filter(|(_, medal)| gathered(&medal.ship) != Factors::default());
        let mut medals: Vec<Named> =
            medals.map(|(name, medal)| self.wording.named(name, None, self.wording.modifiers(&medal.ship), medal.icon.as_deref().and_then(sprite))).collect();
        medals.sort_by(|a, b| a.name.cmp(&b.name));
        medals
    }

    fn aces(&self) -> Vec<Ace> {
        let aces = self.content.aces.iter().map(|(name, ace)| (name, &ace.effect)).filter(|(_, effect)| gathered(effect) != Factors::default());
        let mut aces: Vec<Ace> = aces
            .map(|(name, effect)| Ace { item: self.wording.named(name, None, self.wording.modifiers(effect), None), fighter: gathered(effect)[Factor::AceSpeed] != 0 })
            .collect();
        aces.sort_by(|a, b| a.item.name.cmp(&b.item.name));
        aces
    }

    fn unseen_traits(raw: &[Item]) -> BTreeSet<String> {
        let is = |item: &Item, name: &str, wanted: &str| field(block(item), name).and_then(word).is_some_and(|held| held.eq_ignore_ascii_case(wanted));
        let traits = raw.iter().filter(|root| root.keyword_is("leader_traits")).flat_map(block);
        let unseen = traits.filter(|item| is(item, "trait_type", "personality_trait") || is(item, "show_in_combat", "no"));
        unseen.filter_map(|item| Some(lower(&item.keyword()?.folded()))).collect()
    }

    fn traits(&self, raw: &[Item], terrains: &[Named]) -> Vec<Named> {
        let kinds: BTreeMap<String, Vec<String>> = raw
            .iter()
            .filter(|root| root.keyword_is("leader_traits"))
            .flat_map(block)
            .filter_map(|item| {
                let held = field(block(item), "type")?;
                let kinds = word(held).map_or_else(|| words(block(held)).collect(), |kind| vec![kind]);
                Some((lower(&item.keyword()?.folded()), kinds.iter().map(|kind| kind.to_ascii_lowercase()).collect()))
            })
            .collect();
        let mut traits = Vec::new();
        for held in self.content.leaders.traits.iter() {
            let token = held.name.to_ascii_lowercase();
            let is = |wanted: &str| kinds.get(&token).is_some_and(|kinds| kinds.iter().any(|kind| kind == wanted));
            if !is("navy") && !is("all") {
                continue;
            }
            let mut detail: Vec<Line> = held.blocks.iter().take(2).flat_map(|block| self.wording.modifiers(block)).collect();
            for adjuster in &held.adjusters {
                let sea = terrains.iter().any(|terrain| terrain.key.eq_ignore_ascii_case(&adjuster.key));
                if sea || (is("navy") && adjuster.key.eq_ignore_ascii_case("night")) {
                    detail.extend(self.adjusted(Some(&self.wording.name(&adjuster.key)), adjuster.attack, adjuster.defence, adjuster.movement));
                }
            }
            for unit in held.sub_units.iter().filter(|unit| self.naval.contains(&unit.adjuster.key.to_ascii_lowercase())) {
                let who = self.wording.name(&unit.adjuster.key);
                detail.extend(self.adjusted(Some(&who), unit.adjuster.attack, unit.adjuster.defence, unit.adjuster.movement));
                detail.extend(self.wording.modifiers(&unit.block).into_iter().map(|line| Line { label: format!("{who}: {}", line.label), ..line }));
            }
            if is("navy") || !detail.is_empty() {
                let name = self.wording.first([held.name.as_str(), token.as_str()]);
                traits.push(self.wording.named(&token, name, detail, Some(art::leader_trait(&held.name).handle.to_string())));
            }
        }
        traits
    }
}

struct Shared {
    wording: Arc<Wording>,
    conditions: Arc<Conditions>,
    tree: Arc<Tree>,
    makers: Vec<Item>,
    ideas: Vec<Item>,
    leaders: Vec<Item>,
}

impl Lab {
    fn shared(&self) -> io::Result<Shared> {
        let layers = &self.layers;
        std::thread::scope(|scope| {
            let wording = parallel::spawn(scope, || Wording::shared(layers));
            let admirals = parallel::spawn(scope, || Quarters::roster(layers));
            let ideas = parallel::spawn(scope, || definitions(layers, "common/ideas/"));
            let makers = parallel::spawn(scope, || definitions(layers, "common/military_industrial_organization/organizations/"));
            let (conditions, tree) = (Conditions::shared(layers), Tree::shared(layers, &self.content));
            let leaders = definitions(layers, "common/unit_leader/");
            let (wording, admirals) = (parallel::join(wording), parallel::join(admirals));
            let (ideas, makers) = (parallel::join(ideas), parallel::join(makers));
            admirals?;
            Ok(Shared { wording: wording?, conditions: conditions?, tree: tree?, makers: makers?, ideas: ideas?, leaders: leaders? })
        })
    }

    pub fn catalogue(&self) -> io::Result<Catalogue> {
        self.reading(|| {
            let content = &self.content;
            let Shared { wording, conditions, tree, makers, ideas, leaders } = self.shared()?;
            let naval = content.units.types.values().flat_map(|unit| unit.categories.iter().chain([&unit.key])).cloned().collect();
            let families = category_families().map_err(io::Error::other)?;
            let afloat = |held: &Equipment| !held.is_archetype && content.equipment.category(held) & families.naval != 0 && tree.open(&lower(&held.name));
            let hulls = content.equipment.equipment.iter().enumerate().filter(|(_, held)| afloat(held)).map(|(at, _)| at).collect();
            let shelves = Shelves { content, wording: &wording, conditions: &conditions, tree: &tree, naval, hulls };
            let ready = Ready::shared(&self.layers, content)?;
            let mut catalogue = Catalogue { notes: ready.notes.clone(), ..Catalogue::default() };
            catalogue.content = self.layers.art_stack_key().iter().take(8).map(|byte| format!("{byte:02x}")).collect();
            let mut starts = Vec::new();
            if let Some(layers) = &self.starts {
                for date in bookmarks(layers)? {
                    let held = Starts::new(layers, date);
                    held.fill(&conditions.tags)?;
                    catalogue.years.push(i32::from(date.0));
                    starts.push(held);
                }
            }
            catalogue.countries = shelves.countries(&starts, &mut catalogue.notes)?;
            let mut held = BTreeSet::new();
            for (starts, tag) in starts.iter().flat_map(|starts| conditions.tags.iter().map(move |tag| (starts, tag))) {
                held.extend(starts.get(tag)?.into_iter().flat_map(|start| start.technologies.clone()));
            }
            catalogue.hulls = shelves.hulls(&held, &mut catalogue.notes).map_err(io::Error::other)?;
            catalogue.modules = shelves.modules(&catalogue.hulls, &mut catalogue.notes);
            catalogue.upgrades = shelves.upgrades(&catalogue.hulls, &mut catalogue.notes);
            for hull in &mut catalogue.hulls {
                hull.upgrades.retain(|upgrade| catalogue.upgrades.contains_key(upgrade));
            }
            catalogue.designers = shelves.designers(&makers, &catalogue.hulls, &mut catalogue.notes);
            catalogue.planes = ready.planes.iter().map(|(_, _, plane)| plane.clone()).collect();
            let gear = catalogue
                .hulls
                .iter()
                .map(|hull| &hull.item)
                .chain(catalogue.modules.values().map(|module| &module.item))
                .chain(catalogue.planes.iter().map(|plane| &plane.item))
                .map(|item| (item.key.clone(), item.name.clone()))
                .collect();
            catalogue.technologies = shelves.technologies(&gear, &mut catalogue.notes);
            shelves.doctrines(&mut catalogue);
            catalogue.spirits = shelves.spirits(&ideas, &mut catalogue.notes);
            catalogue.terrains = shelves.terrains();
            catalogue.traits = shelves.traits(&leaders, &catalogue.terrains);
            catalogue.unseen_traits = Shelves::unseen_traits(&leaders);
            catalogue.parts = shelves.parts();
            catalogue.medals = shelves.medals();
            catalogue.aces = shelves.aces();
            catalogue.known = shelves.known();
            catalogue.labels = wording.labels();
            let dynamics = content.dynamics.definitions.values().filter(|held| naval_loadout::spirits::naval(held));
            catalogue.labels.extend(dynamics.map(|held| (held.name.clone(), wording.name(&held.name))));
            catalogue.labels.insert(OWN_BONUSES.into(), "Your Own Bonuses".into());
            catalogue.bonuses = Factor::ALL.iter().map(|factor| factor.name().to_owned()).collect();
            if let Some(layers) = &self.starts {
                let found = enemies::read(&Quarters::open(&self.layers, layers, content)?, &starts, &conditions.tags)?;
                catalogue.countries.sort_by_cached_key(|held| (-found.navies.get(&held.tag).copied().unwrap_or(0), held.name.clone()));
                catalogue.enemies = found.sides;
            }
            Ok(catalogue)
        })
    }
}

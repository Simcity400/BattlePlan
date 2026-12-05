use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use content_reader_defines::defines::Defines;
use content_reader_focus::focus::{Database as FocusDatabase, Focuses};
use content_reader_gfx::gfx::SpriteSet;
use content_reader_key_names::characters::{AdvisorRole, Authored, Characters, PORTRAIT_ROLES, PORTRAIT_SIZES};
use content_reader_key_names::equipment::Database as Equipment;
use content_reader_key_names::unit_leader::Leaders;
use content_reader_key_names::unit_leader::needs::SubUnitNeeds;
use content_reader_layers::ResolvedLayers;
use content_reader_localisation::localisation::Localisation;
use content_reader_military::doctrines::{Database as Doctrines, Presentation as DoctrinePresentation};
use content_reader_military::special_projects::Catalog as SpecialProjects;
use content_reader_military::technology::{FolderDefinition, PresentationName};
use content_reader_politics::decisions::Database as Decisions;
use content_reader_politics::faction_templates::{Catalog as FactionTemplates, FactionTemplateProducts as _};
use content_reader_politics::faction_upgrades::Catalog as FactionUpgrades;
use content_reader_script::localization_binding::BoundLocalization;
use content_reader_politics::ideas::{Idea, IdeaCategory as AuthoredCategory, IdeaContent};
use content_reader_script::sub_units::{SubUnit as UnitIndex, SubUnits};
use dataset::definitions::{AdvisorRole as Advisor, CharacterInfo, Decision, DoctrineFolderInfo, FocusDetails, IconAsset, IdeaCategories, IdeaCategory, IdeaSlot, ResearchFolder, Role, SpecialProjectInfo, SubUnit, TechnologyDetails, TokenOf};
use engine_executable::executable_tables::{self, Tables};

type Loaded<T> = OnceLock<Result<T, String>>;

fn loaded<T>(held: &Loaded<T>, load: impl FnOnce() -> Result<T, String>) -> Result<&T, String> {
    held.get_or_init(load).as_ref().map_err(Clone::clone)
}

fn text_of(bytes: &[u8], what: &str) -> Result<String, String> {
    String::from_utf8(bytes.to_vec()).map_err(|_| format!("{what} is not UTF-8"))
}

pub struct Politics<'a> {
    pub ideas: &'a IdeaContent,
    pub characters: &'a Characters,
}

pub trait Holder {
    fn layers(&self) -> Result<&ResolvedLayers, String>;
    fn tables(&self) -> Option<Tables>;
    fn localisation(&self) -> Result<&Localisation, String>;
    fn politics(&self) -> Result<Politics<'_>, String>;
    fn refused(&self, _why: &str, _token: &str) {}
}

fn scoped<T>(from: &dyn Holder, work: impl FnOnce() -> T) -> T {
    executable_tables::scope(from.tables(), work)
}

fn role_of(mask: u64) -> Result<Role, String> {
    let table = executable_tables::auxiliary_part(|tables| &tables.category_names).map_err(|withheld| format!("The recording's unit category names are unavailable: {withheld}"))?;
    let mut unknown = mask;
    let mut names = Vec::new();
    for &(name, bit) in table {
        if bit != 0 && mask & bit != 0 {
            names.push(name.to_owned());
            unknown &= !bit;
        }
    }
    match (unknown, names.is_empty()) {
        (0, false) => Ok(Role { mask, names }),
        (0, true) => Err("The sub-unit has no unit category".to_owned()),
        (bits, _) => Err(format!("Unknown unit category bits {bits:#x}")),
    }
}

fn idea_of<'a>(from: &dyn Holder, politics: &Politics<'a>, token: &str) -> Result<Option<&'a Idea>, String> {
    politics.ideas.idea(token).map_err(|gap| {
        let why = gap.to_string();
        from.refused(&why, token);
        why
    })
}

fn advisor_of<'a>(from: &dyn Holder, politics: &Politics<'a>, token: &str) -> Result<Option<&'a AdvisorRole>, String> {
    politics.characters.advisor(token).map_err(|gap| {
        let why = gap.to_string();
        from.refused(&why, token);
        why
    })
}

pub fn officers(defines: &Defines) -> std::io::Result<Vec<String>> {
    defines.strings("NCharacter", "OFFICER_CORP_ADVISOR_ENTRIES_IN_MENU")
}

pub fn idea_category_of(category: &AuthoredCategory) -> IdeaCategory {
    let mut slots: Vec<IdeaSlot> = category.slots.iter().map(|slot| IdeaSlot { token: slot.clone(), character: false, seats: 1 }).collect();
    for seat in &category.character_slots {
        match slots.iter_mut().find(|slot| slot.character && slot.token == *seat) {
            Some(slot) => slot.seats = slot.seats.saturating_add(1),
            None => slots.push(IdeaSlot { token: seat.clone(), character: true, seats: 1 }),
        }
    }
    IdeaCategory { token: category.name.clone(), kind: category.kind.clone(), hidden: category.hidden, politics_tab: category.politics_tab, slots }
}

pub struct TechnologyEntry {
    pub database_index: Option<u32>,
    pub presentation: Result<PresentationName, String>,
    pub folders: Vec<String>,
}

pub struct Technologies {
    entries: BTreeMap<String, Vec<TechnologyEntry>>,
    unread: BTreeMap<String, String>,
    stopped: Option<String>,
    unplaced: Option<String>,
    pub folders: Vec<FolderDefinition>,
    untriggered: Vec<ResearchFolder>,
}

impl Technologies {
    fn read(layers: &ResolvedLayers) -> Result<Self, String> {
        let db = content_reader_military::technology::Database::read(layers).map_err(|error| format!("The recording's technology definitions are unreadable: {error}"))?;
        let folders = content_reader_military::technology::read_folders(layers).map_err(|error| format!("The recording's research folders are unreadable: {error}"))?.folders;
        let mut entries: BTreeMap<String, Vec<TechnologyEntry>> = BTreeMap::new();
        let mut unknown_place = None;
        for def in db.definitions {
            if def.database_index.is_none() && unknown_place.is_none() {
                unknown_place = Some(format!("technology {} and every later definition have no known place in load order", def.token));
            }
            entries.entry(def.token.to_ascii_lowercase()).or_default().push(TechnologyEntry { database_index: def.database_index, presentation: def.presentation, folders: def.folders });
        }
        let mut unread: BTreeMap<String, String> = BTreeMap::new();
        let mut stopped = None;
        let mut unplaced = None;
        for file in db.unread {
            unplaced.get_or_insert_with(|| format!("{} is not read whole, so no later template has a known place", file.why));
            match file.tokens {
                Some(tokens) => {
                    for token in tokens {
                        unread.entry(token).or_insert_with(|| file.why.clone());
                    }
                }
                None => {
                    stopped.get_or_insert(file.why);
                }
            }
        }
        let untriggered = folders.iter().map(|folder| ResearchFolder { key: folder.key.clone(), available: folder.available.is_none().then_some(true) }).collect();
        Ok(Self { entries, unread, stopped, unplaced: unplaced.or(unknown_place), folders, untriggered })
    }

    fn unread(&self, token: &str) -> Option<&str> {
        self.unread.get(&token.to_ascii_lowercase()).or(self.stopped.as_ref()).map(String::as_str)
    }

    pub fn lookup(&self, token: &str, at: Option<u32>) -> Result<Option<&TechnologyEntry>, String> {
        let definitions = self.entries.get(&token.to_ascii_lowercase()).map_or(&[][..], Vec::as_slice);
        if let Some(at) = at {
            if let Some(def) = definitions.iter().find(|def| def.database_index == Some(at)) {
                return Ok(Some(def));
            }
            return match &self.unplaced {
                Some(why) => Err(format!("technology {token}: recorded template {at} is no definition of known place, and {why}, so which definition it is is unknown")),
                None if definitions.is_empty() => Ok(None),
                None => Err(format!("technology {token}: recorded template {at} is none of its {} definitions", definitions.len())),
            };
        }
        if let Some(why) = self.unread(token) {
            return Err(format!("technology {token} may be defined in a file not read whole ({why}), and which definition it is was not recorded"));
        }
        let Some(first) = definitions.first() else {
            return Ok(None);
        };
        if definitions[1..].iter().all(|other| other.presentation == first.presentation && other.folders == first.folders) {
            return Ok(Some(first));
        }
        Err(format!("technology {token} is defined {} times with different names or folders, and which definition it is was not recorded", definitions.len()))
    }
}

pub fn resolve_folder(placed: &[String], folders: &[ResearchFolder], undecided: impl FnOnce(&str) -> String) -> Result<Option<String>, String> {
    let mut undefined: Option<&str> = None;
    for key in placed {
        match folders.iter().find(|folder| folder.key == *key) {
            Some(folder) if folder.available == Some(true) => return Ok(Some(folder.key.clone())),
            Some(folder) if folder.available == Some(false) => {}
            Some(_) => return Err(undecided(key)),
            None => {
                undefined.get_or_insert(key.as_str());
            }
        }
    }
    if let Some(key) = undefined {
        return Err(format!("research folder {key} is not defined in common/technology_tags"));
    }
    Ok(None)
}

#[derive(Default)]
pub struct Decoded {
    technologies: Loaded<Technologies>,
    defines: Loaded<Defines>,
    leaders: Loaded<Leaders<String>>,
    decisions: Loaded<Arc<Decisions>>,
    focuses: Loaded<Focuses>,
    continuous_focuses: Loaded<Focuses>,
    sprites: Loaded<SpriteSet>,
    equipment: Loaded<Arc<Equipment>>,
    sub_units: Loaded<SubUnits>,
    sub_unit_needs: Loaded<SubUnitNeeds>,
    naval_orders: Loaded<BTreeMap<String, u32>>,
    special_projects: Loaded<SpecialProjects>,
    faction_upgrades: Loaded<Arc<FactionUpgrades>>,
    faction_templates: Loaded<Arc<FactionTemplates>>,
    doctrines: Loaded<Doctrines>,
    factory_buildings: Loaded<Vec<dataset::definitions::FactoryBuilding>>,
}

impl Decoded {
    pub fn factory_buildings(&self, from: &dyn Holder) -> Result<Vec<dataset::definitions::FactoryBuilding>, String> {
        loaded(&self.factory_buildings, || {
            let layers = from.layers()?;
            let buildings = scoped(from, || content_reader_key_names::buildings::read(layers)).map_err(|error| format!("The recording's building definitions are unreadable: {error}"))?;
            Ok(buildings
                .declaration_order
                .iter()
                .filter(|token| !buildings.ambiguous_factory_types.contains(*token))
                .filter_map(|token| buildings.factory_flags.get(token).map(|flags| (token, flags)))
                .map(|(token, flags)| dataset::definitions::FactoryBuilding {
                    name_key: token.clone(),
                    military_production: flags.military(),
                    naval_production: flags.naval(),
                    general_production: flags.civilian(),
                })
                .filter(|building| building.military_production || building.naval_production || building.general_production)
                .collect())
        })
        .cloned()
    }

    pub fn research_folders(&self, from: &dyn Holder) -> Result<Vec<ResearchFolder>, String> {
        Ok(self.technologies(from)?.untriggered.clone())
    }

    pub fn idea_categories(&self, from: &dyn Holder) -> Result<IdeaCategories, String> {
        let (categories, gap) = from.politics()?.ideas.tags.categories();
        Ok(IdeaCategories { categories: categories.iter().map(idea_category_of).collect(), gap: gap.map(ToString::to_string) })
    }

    pub fn doctrines(&self, from: &dyn Holder) -> Result<&Doctrines, String> {
        loaded(&self.doctrines, || {
            let layers = from.layers()?;
            scoped(from, || content_reader_military::doctrines::read(layers)).map_err(|error| format!("The recording's doctrine definitions are unreadable: {error}"))
        })
    }

    pub fn doctrine_icon(&self, from: &dyn Holder, presentation: Result<Option<&DoctrinePresentation>, String>, token: &str) -> Result<Option<String>, String> {
        match presentation {
            Ok(Some(pres)) if !pres.icon.is_empty() => {
                let sprite = text_of(&pres.icon, "Doctrine sprite")?;
                match self.sprites(from)?.find(&sprite)? {
                    Some(_) => Ok(Some(sprite)),
                    None => Err(format!("doctrine {token}: sprite {sprite} is not declared in the recording's content")),
                }
            }
            Ok(_) => Ok(None),
            Err(why) => Err(why),
        }
    }

    pub fn doctrine_folders(&self, from: &dyn Holder) -> Result<Vec<String>, String> {
        let db = self.doctrines(from)?;
        let _ = db.folder_presentation(b"")?;
        let mut out = Vec::with_capacity(db.folder_order.len());
        for token in &db.folder_order {
            if let Some(pres) = db.folder_presentations.get(token) {
                out.push(text_of(&pres.token, "Doctrine folder token")?);
            }
        }
        Ok(out)
    }

    pub fn doctrine_folder(&self, from: &dyn Holder, token: &str) -> Result<Option<DoctrineFolderInfo>, String> {
        let db = self.doctrines(from)?;
        let exact = db.folder_exact(token.as_bytes());
        let presentation = db.folder_presentation(token.as_bytes());
        if matches!((&exact, &presentation), (Ok(None), Ok(None))) {
            return Ok(None);
        }
        let name_key = match exact {
            Ok(Some(entry)) if !entry.name.is_empty() => text_of(&entry.name, "Doctrine folder name key").map(Some),
            Ok(_) => Ok(None),
            Err(why) => Err(why),
        };
        let icon = self.doctrine_icon(from, presentation, token);
        Ok(Some(DoctrineFolderInfo { name_key, icon }))
    }

    pub fn technologies(&self, from: &dyn Holder) -> Result<&Technologies, String> {
        loaded(&self.technologies, || {
            let layers = from.layers()?;
            scoped(from, || Technologies::read(layers))
        })
    }

    pub fn technology_icon(&self, from: &dyn Holder, token: &str) -> Result<Option<String>, String> {
        let sprite_name = format!("GFX_{token}_medium");
        self.sprites(from).and_then(|sprites| sprites.find(&sprite_name)).map(|found| found.map(|_| sprite_name))
    }

    pub fn technology_details(&self, from: &dyn Holder, token: &str, database_index: Option<u32>) -> Result<Option<TechnologyDetails>, String> {
        let index = self.technologies(from)?;
        let Some(entry) = index.lookup(token, database_index)? else {
            return Ok(None);
        };
        let folder = resolve_folder(&entry.folders, &index.untriggered, |_| FOLDER_BY_TRIGGER.to_owned());
        Ok(Some(TechnologyDetails { name_key: Err(NO_TECHNOLOGY_NAMES.to_owned()), folder, icon: self.technology_icon(from, token) }))
    }

    pub fn defines(&self, from: &dyn Holder) -> Result<&Defines, String> {
        loaded(&self.defines, || {
            let layers = from.layers()?;
            scoped(from, || content_reader_defines::defines::for_layers(layers)).map_err(|error| format!("The recording's defines are unreadable: {error}"))
        })
    }

    pub fn leaders(&self, from: &dyn Holder) -> Result<&Leaders<String>, String> {
        loaded(&self.leaders, || {
            let layers = from.layers()?;
            scoped(from, || Leaders::<String>::load(layers, &|_| None)).map_err(|error| format!("The recording's leader definitions are unreadable: {error}"))
        })
    }

    pub fn decisions(&self, from: &dyn Holder) -> Result<&Arc<Decisions>, String> {
        loaded(&self.decisions, || {
            let layers = from.layers()?;
            scoped(from, || content_reader_politics::decisions::read_shared(layers)).map_err(|error| format!("The recording's decisions are unreadable: {error}"))
        })
    }

    pub fn focuses_in(&self, from: &dyn Holder, continuous: bool) -> Result<&Focuses, String> {
        if continuous {
            loaded(&self.continuous_focuses, || {
                let layers = from.layers()?;
                scoped(from, || content_reader_focus::focus::read_database(layers, FocusDatabase::Continuous))
                    .map(|(focuses, _)| focuses)
                    .map_err(|error| format!("The recording's continuous focuses are unreadable: {error}"))
            })
        } else {
            loaded(&self.focuses, || {
                let layers = from.layers()?;
                scoped(from, || content_reader_focus::focus::read_national(layers))
                    .map(|(focuses, _)| focuses)
                    .map_err(|error| format!("The recording's national focuses are unreadable: {error}"))
            })
        }
    }

    pub fn sprites(&self, from: &dyn Holder) -> Result<&SpriteSet, String> {
        loaded(&self.sprites, || {
            let layers = from.layers()?;
            scoped(from, || content_reader_gfx::gfx::read(layers)).map_err(|error| format!("The recording's sprite catalogue is unreadable: {error}"))
        })
    }

    pub fn equipment(&self, from: &dyn Holder) -> Result<&Arc<Equipment>, String> {
        loaded(&self.equipment, || {
            let layers = from.layers()?;
            let db = scoped(from, || Equipment::shared_complete(layers)).map_err(|error| format!("The recording's equipment definitions are unreadable: {error}"))?;
            if let Some(why) = &db.lost {
                return Err(format!("The recording's equipment definitions are refused: {why}"));
            }
            Ok(db)
        })
    }

    pub fn sub_units(&self, from: &dyn Holder) -> Result<&SubUnits, String> {
        loaded(&self.sub_units, || {
            let layers = from.layers()?;
            scoped(from, || content_reader_key_names::unit_leader::sub_units(layers)).map_err(|error| format!("The recording's sub-unit definitions are unreadable: {error}"))
        })
    }

    fn sub_unit_needs(&self, from: &dyn Holder) -> Result<&SubUnitNeeds, String> {
        loaded(&self.sub_unit_needs, || {
            let layers = from.layers()?;
            let equipment = self.equipment(from)?;
            scoped(from, || SubUnitNeeds::read(layers, equipment)).map_err(|error| format!("The recording's sub-unit equipment needs are unreadable: {error}"))
        })
    }

    fn naval_orders(&self, from: &dyn Holder) -> Result<&BTreeMap<String, u32>, String> {
        loaded(&self.naval_orders, || {
            let units = self.sub_units(from)?;
            if let Some(gap) = units.gap() {
                return Err(format!("The recording's sub-unit content order is uncertain: {gap}"));
            }
            let mut orders = BTreeMap::new();
            let mut next = 0u32;
            for unit in units.in_content_order() {
                if units.naval(unit) != Ok(true) {
                    continue;
                }
                if let Ok(name) = std::str::from_utf8(unit) {
                    orders.entry(name.to_ascii_lowercase()).or_insert_with(|| {
                        let ordinal = next;
                        next = next.saturating_add(1);
                        ordinal
                    });
                }
            }
            Ok(orders)
        })
    }

    fn special_projects(&self, from: &dyn Holder) -> Result<&SpecialProjects, String> {
        loaded(&self.special_projects, || {
            let layers = from.layers()?;
            scoped(from, || SpecialProjects::read(layers)).map_err(|error| format!("The recording's special project definitions are unreadable: {error}"))
        })
    }

    pub fn faction_upgrades(&self, from: &dyn Holder) -> Result<&Arc<FactionUpgrades>, String> {
        loaded(&self.faction_upgrades, || {
            let layers = from.layers()?;
            scoped(from, || content_reader_politics::faction_upgrades::cached(layers)).map_err(|error| format!("The recording's faction upgrade definitions are unreadable: {error}"))
        })
    }

    pub fn bound(&self, from: &dyn Holder, bound: &BoundLocalization, token_of: &mut TokenOf<'_>) -> Result<String, String> {
        if bound.is_empty() {
            return Ok(String::new());
        }
        let localisation = from.localisation()?;
        let text = content_reader_politics::faction_templates::bound_name(bound, localisation, |name| token_of(name))?;
        if let Some(open) = text.find('[') {
            let end = text[open..].find(']').map_or(text.len(), |at| open + at + 1);
            return Err(format!("the name holds the scripted expression {:?}, which the game evaluates for the faction and the country viewing it at the hour", &text[open..end]));
        }
        content_reader_localisation::localisation::plain_text(&text)
    }

    pub fn faction_template(&self, from: &dyn Holder, template: &str, token_of: &mut TokenOf<'_>) -> Result<Option<String>, String> {
        let templates = loaded(&self.faction_templates, || from.layers()?.faction_templates())?;
        let Some(bound) = templates.get(template)? else { return Ok(None) };
        self.bound(from, bound, token_of).map(Some).map_err(|why| format!("Faction template {template:?}: {why}"))
    }

    pub fn idea(&self, from: &dyn Holder, token: &str) -> Result<Option<dataset::definitions::Idea>, String> {
        let politics = from.politics()?;
        Ok(idea_of(from, &politics, token)?.map(|idea| dataset::definitions::Idea { name_key: idea.name.clone().filter(|name| !name.is_empty()), law: idea.law, slot: idea.group.clone() }))
    }

    pub fn idea_category(&self, from: &dyn Holder, slot: &str) -> Result<Option<String>, String> {
        let (categories, gap) = from.politics()?.ideas.tags.categories();
        match categories.iter().find(|category| category.slots.iter().any(|held| held == slot)) {
            Some(category) => Ok(Some(category.name.clone())),
            None => gap.map_or(Ok(None), |gap| Err(gap.to_string())),
        }
    }

    pub fn decision(&self, from: &dyn Holder, token: &str) -> Result<Option<Decision>, String> {
        let decisions = self.decisions(from)?;
        match decisions.decision(token.as_bytes())? {
            Some(decision) => Ok(Some(Decision { category: text_of(&decision.category, "The decision's category")? })),
            None => Ok(None),
        }
    }

    pub fn define_fixed5(&self, from: &dyn Holder, section: &str, name: &str) -> Result<i64, String> {
        self.defines(from)?.fixed5(section, name).map_err(|error| error.to_string())
    }

    pub fn define_i32(&self, from: &dyn Holder, section: &str, name: &str) -> Result<i32, String> {
        let defines = self.defines(from)?;
        let _ = defines.number(section, name).map_err(|error| error.to_string())?;
        defines.int32(section, name).map_err(|error| error.to_string())
    }

    pub fn define_fixed5_array(&self, from: &dyn Holder, section: &str, name: &str) -> Result<Vec<i64>, String> {
        self.defines(from)?.fixed5_array(section, name).map_err(|error| error.to_string())
    }

    pub fn leader_skill_cost(&self, from: &dyn Holder, skill: i32, category: i32) -> Result<Option<i32>, String> {
        let skills = &self.leaders(from)?.skills;
        if !skills.conditions().is_empty() {
            let conditions: Vec<String> = skills.conditions().iter().map(|condition| format!("{} at {}", condition.modifier, condition.place)).collect();
            return Err(format!("Leader skill levels depend on an unrecorded modifier registry: {}", conditions.join("; ")));
        }
        skills.next_required_experience(skill, category).ok_or_else(|| format!("Leader skill levels are unsupported: {}", skills.warnings().join("; ")))
    }

    pub fn leader_trait_required(&self, from: &dyn Holder, token: &str) -> Result<Option<i32>, String> {
        Ok(self.leaders(from)?.traits.get(token).map(|trait_def| trait_def.required_experience()))
    }

    pub fn sub_unit(&self, from: &dyn Holder, token: &str) -> Result<Option<SubUnit>, String> {
        let units = self.sub_units(from)?;
        let index = match units.get(token) {
            UnitIndex::Index(index) => index,
            UnitIndex::Unknown => return Ok(None),
            UnitIndex::Uncertain(why) => return Err(format!("Sub-unit {token}: {why}")),
        };
        let registered = units.name(index).transpose()?.ok_or_else(|| format!("Sub-unit {token}: registered name unavailable"))?;
        let order = units
            .in_content_order()
            .position(|candidate| candidate.eq_ignore_ascii_case(registered.as_bytes()))
            .and_then(|at| u32::try_from(at).ok())
            .unwrap_or(index);
        let group = units.group(registered.as_bytes())?.map(str::to_owned);
        let naval = units.naval(registered.as_bytes());
        let naval_order = self.naval_orders(from).ok().and_then(|orders| orders.get(&registered.to_ascii_lowercase()).copied());
        let requirements = self.sub_unit_needs(from)?.get(registered).map(<[_]>::to_vec).unwrap_or_default();
        let role = units.category(registered.as_bytes()).and_then(|mask| scoped(from, || role_of(mask)));
        Ok(Some(SubUnit { group, order, naval, naval_order, requirements, role }))
    }

    pub fn sub_unit_name(&self, from: &dyn Holder, index: u32) -> Result<Option<String>, String> {
        self.sub_units(from)?.name(index).transpose().map(|name| name.map(str::to_owned))
    }

    pub fn focus_details(&self, from: &dyn Holder, token: &str, continuous: bool, tag: Option<&str>) -> Result<Option<FocusDetails>, String> {
        let db = if continuous { FocusDatabase::Continuous } else { FocusDatabase::National };
        let focuses = self.focuses_in(from, continuous)?;
        let Some(def) = focuses.get_in(db, token).map_err(|gap| format!("focus {token}: {gap}"))? else {
            return Ok(None);
        };
        let duration_fixed5 = if continuous {
            Ok(None)
        } else if let Some(cost) = def.cost {
            self.defines(from)
                .and_then(|defines| defines.number("NFocus", "FOCUS_POINT_DAYS").map_err(|error| error.to_string()))
                .map(|point_days| dataset::definitions::focus_duration_fixed5(cost, point_days))
        } else {
            Ok(None)
        };
        let icon = match self.sprites(from) {
            Err(why) => Err(why),
            Ok(sprites) => {
                let mut found = None;
                let mut sprite_err = None;
                for name in def.button_sprite_overrides(token, tag) {
                    match sprites.find(&name) {
                        Ok(Some(_)) => {
                            found = Some(name);
                            break;
                        }
                        Ok(None) => {}
                        Err(why) => {
                            sprite_err = Some(why);
                            break;
                        }
                    }
                }
                if let Some(why) = sprite_err {
                    Err(why)
                } else if let Some(name) = found {
                    Ok(Some(name))
                } else {
                    match def.icon(None, |trigger| if trigger.is_empty() { Ok(true) } else { Err(format!("focus {token}: icon depends on triggers whose historical operands are not read")) }) {
                        Ok(chosen) => {
                            let candidate = chosen.unwrap_or(content_reader_focus::focus::UNKNOWN_ICON);
                            match sprites.find(candidate) {
                                Ok(Some(_)) => Ok(Some(candidate.to_owned())),
                                Ok(None) => Err(format!("focus {token}: sprite {candidate} is not declared in the recording's content")),
                                Err(why) => Err(why),
                            }
                        }
                        Err(why) => Err(why),
                    }
                }
            }
        };
        Ok(Some(FocusDetails { name_key: def.localisation.clone(), duration_fixed5, icon }))
    }

    pub fn idea_category_info(&self, from: &dyn Holder, name: &str) -> Result<Option<IdeaCategory>, String> {
        from.politics()?.ideas.tags.resolve(name).map(|found| found.map(idea_category_of)).map_err(|gap| gap.to_string())
    }

    pub fn idea_icon(&self, from: &dyn Holder, token: &str, character: Option<&str>, tag: Option<&str>) -> Result<Option<IconAsset>, String> {
        let politics = from.politics()?;
        let idea = idea_of(from, &politics, token)?;
        let sprites = self.sprites(from)?;
        if let Some(idea) = idea {
            for name in idea.sprite_candidates(tag) {
                if sprites.find(&name)?.is_some() {
                    return Ok(Some(IconAsset::Sprite(name)));
                }
            }
            return Ok(None);
        }
        let role = advisor_of(from, &politics, token).ok().flatten();
        let advisor = character.filter(|text| !text.is_empty()).or_else(|| role.map(|role| role.character.as_str()));
        if let Some(script_token) = advisor
            && let Some(info) = self.character_info(from, script_token)?
        {
            match info.small_portrait {
                Ok(Some(asset)) => return Ok(Some(asset)),
                Err(why) => return Err(why),
                Ok(None) => {}
            }
        }
        let fallback = format!("GFX_idea_{token}");
        Ok(sprites.find(&fallback)?.map(|_| IconAsset::Sprite(fallback)))
    }

    pub fn idea_description_key(&self, from: &dyn Holder, token: &str) -> Result<Option<String>, String> {
        let politics = from.politics()?;
        let idea = idea_of(from, &politics, token)?;
        let localisation = from.localisation()?;
        let base = idea.map_or(token, |idea| idea.token.as_str());
        let own = format!("{base}_desc");
        if localisation.get(&own).is_some() {
            return Ok(Some(own));
        }
        if let Some(name) = idea.and_then(|idea| idea.name.as_deref()) {
            let named = format!("{name}_desc");
            if localisation.get(&named).is_some() {
                return Ok(Some(named));
            }
        }
        Ok(None)
    }

    pub fn character_info(&self, from: &dyn Holder, script_token: &str) -> Result<Option<CharacterInfo>, String> {
        let characters = from.politics()?.characters;
        let name_lookup = characters.name(script_token);
        let portrait_lookup = characters.portraits(script_token);
        if matches!((&name_lookup, &portrait_lookup), (Ok(None), Ok(None))) {
            return Ok(None);
        }
        let name_key = match name_lookup {
            Err(gap) => Err(gap.to_string()),
            Ok(None | Some(Authored::Missing)) => Ok(None),
            Ok(Some(Authored::Asset(key))) => Ok(Some(key.clone())),
            Ok(Some(Authored::Unknown(cause))) => Err(cause.clone()),
            Ok(Some(Authored::Ambiguous(keys))) => Err(format!("character {script_token}: alternatives name different keys ({})", keys.iter().cloned().collect::<Vec<_>>().join(", "))),
        };
        let small_portrait = match portrait_lookup {
            Err(gap) => Err(gap.to_string()),
            Ok(None) => Ok(None),
            Ok(Some(portraits)) => {
                let mut resolved = Ok(None);
                for role in PORTRAIT_ROLES {
                    match portraits.get(&(role.to_owned(), PORTRAIT_SIZES[0].to_owned())) {
                        Some(Authored::Asset(name)) => {
                            resolved = match self.sprites(from).and_then(|sprites| sprites.find(name)) {
                                Ok(Some(_)) => Ok(Some(IconAsset::Sprite(name.clone()))),
                                Ok(None) if name.starts_with("GFX_") => Err(format!("character {script_token}: portrait sprite {name} is not declared in the recording's content")),
                                Ok(None) => Ok(Some(IconAsset::Texture(name.clone()))),
                                Err(why) => Err(why),
                            };
                            break;
                        }
                        Some(Authored::Ambiguous(names)) => {
                            resolved = Err(format!("character {script_token}: small portrait ({role}) is ambiguous: {names:?}"));
                            break;
                        }
                        Some(Authored::Unknown(cause)) => {
                            resolved = Err(format!("character {script_token}: small portrait ({role}) is unknown: {cause}"));
                            break;
                        }
                        Some(Authored::Missing) | None => {}
                    }
                }
                resolved
            }
        };
        Ok(Some(CharacterInfo { name_key, small_portrait }))
    }

    pub fn advisor_character(&self, from: &dyn Holder, idea_token: &str) -> Result<Option<Advisor>, String> {
        let politics = from.politics()?;
        advisor_of(from, &politics, idea_token).map(|found| found.map(|role| Advisor { character: role.character.clone(), slot: role.slot.clone() }))
    }

    pub fn special_project(&self, from: &dyn Holder, token: &str, tag: Option<&str>) -> Result<Option<SpecialProjectInfo>, String> {
        const PLACEHOLDER_ICON: &str = "GFX_PLACEHOLDER_sp_project_icon";
        let catalog = self.special_projects(from)?;
        if let Some(why) = &catalog.unsettled {
            return Err(why.clone());
        }
        let Some(definition) = catalog.projects.get(token) else {
            return Ok(None);
        };
        if let Some(why) = &definition.refusal {
            return Err(why.clone());
        }
        let localisation = from.localisation()?;
        let tag = tag.filter(|t| !t.is_empty());
        let country_key = |base: &str| -> String {
            if let Some(tag) = tag {
                let prefixed = format!("{tag}_{base}");
                if localisation.get(&prefixed).is_some() {
                    return prefixed;
                }
            }
            base.to_owned()
        };
        let authored = definition.name.as_deref().filter(|s| !s.is_empty()).unwrap_or(token);
        let name_key = country_key(authored);
        let specialization = definition.specialization.clone();
        let specialization_key = match &definition.specialization {
            None => Ok(None),
            Some(kind) if catalog.specializations.contains(kind) => Ok(Some(country_key(kind))),
            Some(kind) => Err(format!("project {token}: specialization {kind} is absent from content")),
        };
        let icon = match self.sprites(from) {
            Err(why) => Err(why),
            Ok(sprites) => {
                if let Some(custom) = definition.icon.as_deref().filter(|s| !s.is_empty()) {
                    match sprites.find(custom) {
                        Ok(Some(_)) => Ok(Some(custom.to_owned())),
                        Ok(None) => Err(format!("project {token}: sprite {custom} is not declared in the recording's content")),
                        Err(why) => Err(why),
                    }
                } else {
                    let prefix = if token.starts_with("GFX_") { "" } else { "GFX_" };
                    let mut chosen: Result<Option<String>, String> = Ok(None);
                    if let Some(tag) = tag {
                        let candidate = format!("{prefix}{tag}_{token}");
                        match sprites.find(&candidate) {
                            Ok(Some(_)) => chosen = Ok(Some(candidate)),
                            Ok(None) => {}
                            Err(why) => chosen = Err(why),
                        }
                    }
                    if matches!(chosen, Ok(None)) {
                        let generic = format!("{prefix}{token}");
                        match sprites.find(&generic) {
                            Ok(Some(_)) => chosen = Ok(Some(generic)),
                            Ok(None) => match sprites.find(PLACEHOLDER_ICON) {
                                Ok(Some(_)) => chosen = Ok(Some(PLACEHOLDER_ICON.to_owned())),
                                Ok(None) => {}
                                Err(why) => chosen = Err(why),
                            },
                            Err(why) => chosen = Err(why),
                        }
                    }
                    chosen
                }
            }
        };
        Ok(Some(SpecialProjectInfo { name_key, specialization, specialization_key, icon }))
    }

    pub fn faction_upgrade_group_name_key(&self, from: &dyn Holder, token: &str) -> Result<Option<String>, String> {
        let catalog = self.faction_upgrades(from)?;
        let def = catalog.group(token.as_bytes())?;
        let key = def.name.as_deref().ok_or_else(|| format!("Faction upgrade group {token}: authored name is unavailable"))?;
        text_of(key, "The faction upgrade group's name key").map(Some)
    }
}

pub const NO_DEFINITIONS: &str = "This content definition is not yet read from this recording format, so values that need it are not recorded";
pub const NO_TECHNOLOGY_NAMES: &str = "A technology's name is not yet read from this recording format: it can depend on the game's triggers, which are not read here, so the name is not recorded";
pub const FOLDER_BY_TRIGGER: &str = "This technology's research folder is decided by the game's triggers: it is placed in a folder with an availability trigger before any folder without one, and the recorder does not read triggers, so the folder is not recorded";
pub const NO_IDEA_NAMES: &str = "A country's own name for an idea is not yet read from this recording format: it is chosen through idea naming, which is not read here, so the name is not recorded";

pub(crate) struct Recorded {
    content: Arc<crate::content::Content>,
    decoded: Decoded,
}

impl Recorded {
    pub(crate) fn new(content: Arc<crate::content::Content>) -> Self {
        Self { content, decoded: Decoded::default() }
    }
}

fn refused<T>() -> Result<T, String> {
    Err(NO_DEFINITIONS.to_owned())
}

mod source {
    use dataset::definitions::*;

    use super::{NO_IDEA_NAMES, Recorded, refused};

    impl DefinitionSource for Recorded {
        fn recorded_stack(&self) -> Option<std::sync::Arc<dyn std::any::Any + Send + Sync>> {
            self.content.stack().ok().map(|stack| stack as std::sync::Arc<dyn std::any::Any + Send + Sync>)
        }

        fn idea(&self, token: &str) -> Result<Option<Idea>, String> {
            self.decoded.idea(&*self.content, token)
        }

        fn idea_category(&self, slot: &str) -> Result<Option<String>, String> {
            self.decoded.idea_category(&*self.content, slot)
        }

        fn decision(&self, token: &str) -> Result<Option<Decision>, String> {
            self.decoded.decision(&*self.content, token)
        }

        fn focus(&self, _token: &str) -> Result<Option<Focus>, String> {
            refused()
        }

        fn faction_template(&self, template: &str, token_of: &mut TokenOf<'_>) -> Result<Option<String>, String> {
            self.decoded.faction_template(&*self.content, template, token_of)
        }

        fn faction_goal(&self, _goal: &str, _token_of: &mut TokenOf<'_>) -> Result<Option<Goal>, String> {
            refused()
        }

        fn leader_trait(&self, _ordinal: u32) -> Result<Option<LeaderTrait>, String> {
            refused()
        }

        fn operation(&self, _token: &str) -> Result<Option<Operation>, String> {
            refused()
        }

        fn strategic_region(&self, _id: u32) -> Result<Option<StrategicRegion>, String> {
            refused()
        }

        fn terrain(&self, _name: &str) -> Result<Option<Terrain>, String> {
            refused()
        }

        fn state(&self, _id: u32) -> Result<Option<State>, String> {
            refused()
        }

        fn building(&self, _token: &str) -> Result<Option<Building>, String> {
            refused()
        }

        fn factory_buildings(&self) -> Result<Vec<FactoryBuilding>, String> {
            self.decoded.factory_buildings(&*self.content)
        }

        fn define_fixed5(&self, section: &str, name: &str) -> Result<i64, String> {
            self.decoded.define_fixed5(&*self.content, section, name)
        }

        fn define_i32(&self, section: &str, name: &str) -> Result<i32, String> {
            self.decoded.define_i32(&*self.content, section, name)
        }

        fn leader_skill_cost(&self, skill: i32, category: i32) -> Result<Option<i32>, String> {
            self.decoded.leader_skill_cost(&*self.content, skill, category)
        }

        fn sprite(&self, _name: &str) -> Result<Option<Sprite>, String> {
            refused()
        }

        fn ideology(&self, _token: &str) -> Result<Option<Ideology>, String> {
            refused()
        }

        fn power_balance(&self, _token: &str) -> Result<Option<PowerBalance>, String> {
            refused()
        }

        fn sub_unit(&self, token: &str) -> Result<Option<SubUnit>, String> {
            self.decoded.sub_unit(&*self.content, token)
        }

        fn sub_unit_name(&self, index: u32) -> Result<Option<String>, String> {
            self.decoded.sub_unit_name(&*self.content, index)
        }

        fn equipment_archetype(&self, _token: &str) -> Result<Option<String>, String> {
            refused()
        }

        fn air_archetype_order(&self, _archetype: &str) -> Result<Option<u32>, String> {
            refused()
        }

        fn equipment_type_icon(&self, _archetype: &str, _tag: Option<&str>) -> Result<Option<String>, String> {
            refused()
        }

        fn variant_icon(&self, _query: &VariantIconQuery) -> Result<Option<Picture>, String> {
            refused()
        }

        fn gui_button_tooltip(&self, _window: &str, _button: &str) -> Result<Option<String>, String> {
            refused()
        }

        fn idea_name(&self, _query: IdeaNameQuery<'_>) -> Result<Option<IdeaName>, String> {
            Err(NO_IDEA_NAMES.to_owned())
        }

        fn leader_trait_name_key(&self, _token: &str, _tag: &str) -> Result<Option<String>, String> {
            refused()
        }

        fn decision_name_key(&self, _token: &str, _tag: &str, _cosmetic: &str, _ruling_group: &str) -> Result<Option<String>, String> {
            refused()
        }

        fn faction_goal_icon(&self, _goal: &str) -> Result<Option<String>, String> {
            refused()
        }

        fn gui_icon_sprite(&self, _window: &str, _icon: &str) -> Result<Option<String>, String> {
            refused()
        }

        fn leader_trait_required(&self, token: &str) -> Result<Option<i32>, String> {
            self.decoded.leader_trait_required(&*self.content, token)
        }

        fn country_name_with(&self, _chain: &[NamingLook], _suffix: &str) -> Result<String, String> {
            refused()
        }

        fn war_goal_name_prefix(&self, _goal_type: &str) -> Result<String, String> {
            refused()
        }

        fn event(&self, _token: &str) -> Result<Option<Event>, String> {
            refused()
        }

        fn decision_icon(&self, _token: &str) -> Result<Option<String>, String> {
            refused()
        }

        fn division_name_group(&self, _group: &[u8], _order: i32, _ordered: bool) -> Result<String, String> {
            refused()
        }

        fn medal(&self, _ordinal: i32, _token: &str) -> Result<Option<Medal>, String> {
            refused()
        }

        fn define_fixed5_array(&self, section: &str, name: &str) -> Result<Vec<i64>, String> {
            self.decoded.define_fixed5_array(&*self.content, section, name)
        }

        fn focus_details(&self, token: &str, continuous: bool, tag: Option<&str>) -> Result<Option<FocusDetails>, String> {
            self.decoded.focus_details(&*self.content, token, continuous, tag)
        }

        fn idea_categories(&self) -> Result<IdeaCategories, String> {
            self.decoded.idea_categories(&*self.content)
        }

        fn idea_category_info(&self, name: &str) -> Result<Option<IdeaCategory>, String> {
            self.decoded.idea_category_info(&*self.content, name)
        }

        fn idea_icon(&self, token: &str, character: Option<&str>, tag: Option<&str>) -> Result<Option<IconAsset>, String> {
            self.decoded.idea_icon(&*self.content, token, character, tag)
        }

        fn idea_description_key(&self, token: &str) -> Result<Option<String>, String> {
            self.decoded.idea_description_key(&*self.content, token)
        }

        fn character_info(&self, script_token: &str) -> Result<Option<CharacterInfo>, String> {
            self.decoded.character_info(&*self.content, script_token)
        }

        fn advisor_character(&self, idea_token: &str) -> Result<Option<AdvisorRole>, String> {
            self.decoded.advisor_character(&*self.content, idea_token)
        }

        fn province_strategic_region(&self, _province: u32) -> Result<Option<u32>, String> {
            refused()
        }

        fn province_state(&self, _province: u32) -> Result<Option<u32>, String> {
            refused()
        }

        fn research_folders(&self) -> Result<Vec<ResearchFolder>, String> {
            self.decoded.research_folders(&*self.content)
        }

        fn technology_details(&self, token: &str, database_index: Option<u32>) -> Result<Option<TechnologyDetails>, String> {
            self.decoded.technology_details(&*self.content, token, database_index)
        }

        fn doctrine_folders(&self) -> Result<Vec<String>, String> {
            self.decoded.doctrine_folders(&*self.content)
        }

        fn doctrine_folder(&self, token: &str) -> Result<Option<DoctrineFolderInfo>, String> {
            self.decoded.doctrine_folder(&*self.content, token)
        }

        fn doctrine_grand(&self, _token: &str) -> Result<Option<DoctrineChoice>, String> {
            refused()
        }

        fn doctrine_track_name_key(&self, _grand_token: &str, _track_ordinal: usize) -> Result<Option<String>, String> {
            refused()
        }

        fn doctrine_sub(&self, _token: &str) -> Result<Option<DoctrineSubInfo>, String> {
            refused()
        }

        fn special_project(&self, token: &str, tag: Option<&str>) -> Result<Option<SpecialProjectInfo>, String> {
            self.decoded.special_project(&*self.content, token, tag)
        }

        fn faction_goal_details(&self, _goal: &str, _token_of: &mut TokenOf<'_>) -> Result<Option<FactionGoalDetails>, String> {
            refused()
        }

        fn faction_upgrade_name_key(&self, _token: &str) -> Result<Option<String>, String> {
            refused()
        }

        fn faction_upgrade_group_name_key(&self, token: &str) -> Result<Option<String>, String> {
            self.decoded.faction_upgrade_group_name_key(&*self.content, token)
        }

        fn province_terrain(&self, _province: u32) -> Result<Option<String>, String> {
            refused()
        }

        fn digest(&self, hash: &mut Hasher) {
            let language = self.content.language();
            hash.update(b"recording-facts/definitions/v1");
            hash.update(&(language.len() as u64).to_le_bytes());
            hash.update(language.as_bytes());
            hash.update(blake3::hash(self.content.pack()).as_bytes());
        }
    }
}

use std::collections::{BTreeMap, HashMap};
use std::ops::Deref;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};

use content_reader_defines::defines::Defines;
use content_reader_focus::focus::{Database as FocusDatabase, StaticFocuses, StaticIcon};
use content_reader_gfx::gfx::SpriteSet;
use content_reader_key_names::characters::{Authored, Characters, PORTRAIT_ROLES, StaticAdvisor, StaticCharacters};
use content_reader_key_names::equipment::Database as Equipment;
use content_reader_key_names::unit_leader::{Leaders, Traits as LeaderTraits};
use content_reader_key_names::unit_leader::needs::{DesignerNeeds, counter_sprites};
use content_reader_layers::ResolvedLayers;
use content_reader_layers::content::ResolvedContent;
use content_reader_localisation::localisation::Localisation;
use content_reader_military::doctrines::{Database as Doctrines, Presentation as DoctrinePresentation};
use content_reader_military::special_projects::Catalog as SpecialProjects;
use content_reader_military::technology::{FolderDefinition, PresentationName};
use content_reader_politics::decisions::Database as Decisions;
use content_reader_politics::faction_templates::{Catalog as FactionTemplates, FactionTemplateProducts as _};
use content_reader_politics::faction_upgrades::Catalog as FactionUpgrades;
use content_reader_script::localization_binding::BoundLocalization;
use content_reader_politics::idea_names::{self, CountryLook, IdeaCountry};
use content_reader_politics::ideas::{IdeaCategory as AuthoredCategory, IdeaContent, IdeaTags, StaticIdea, StaticIdeas};
use content_reader_politics::names::NameLists;
use content_reader_script::sub_units::{SubUnit as UnitIndex, SubUnits};
use replay_country_names::country_names::CountryNames;
use replay_country_names::{NamingAppearance, NamingRows, naming_operands};
use content_reader_division_names::division_names::Database as DivisionNames;
use content_reader_events::events::LazyEvents;
use content_reader_events::on_actions::AceEvents;
use content_reader_gui::gui::native::Guis;
use content_reader_key_names::buildings::{BuildingType, Buildings};
use content_reader_key_names::ideologies::Ideologies;
use content_reader_key_names::terrain::TerrainDefinitions;
use content_reader_map::map::{ProvinceDefinition, ProvinceKind};
use content_reader_military::intelligence::Intelligence;
use content_reader_military::unit_medals::Medals;
use content_reader_politics::faction_goals::Catalog as Goals;
use content_reader_politics::power_balance::Database as PowerBalances;
use content_reader_regions::regions::StrategicRegions;
use content_reader_states::states::States;
use content_reader_wargoals::wargoals::Names as WarNames;
use dataset::definitions::{
    AdvisorRole as Advisor, Building, CharacterInfo, Decision, DoctrineChoice, DoctrineFolderInfo, DoctrineReward, DoctrineSubInfo, Event, FactionGoalDetails, FocusDetails, Goal, IconAsset, IdeaCategories, IdeaCategory, IdeaSlot, Ideology, LeaderSkillValues, LeaderTrait, LeaderTraitValues, Medal, ModifierAmount, ModifierBlock, NamingLook, Operation, PowerBalance,
    PowerBalanceRange, ResearchFolder, Role, SpecialProjectInfo, Sprite, StatAdjuster, State, StrategicRegion, SubUnit, SubUnitValues, TechnologyDetails, Terrain, TokenOf,
};
use engine_executable::executable_tables::{self, Tables};

type Loaded<T> = OnceLock<Result<T, String>>;

fn loaded<'a, T>(from: &dyn Holder, held: &'a Loaded<T>, load: impl FnOnce() -> Result<T, String>) -> Result<&'a T, String> {
    held.get_or_init(|| {
        let _loading = from.loading_guard();
        let result = load();
        if let Err(why) = &result {
            from.unread(why);
        }
        drop(_loading);
        from.release_if_unheld();
        result
    })
    .as_ref()
    .map_err(Clone::clone)
}

fn text_of(bytes: &[u8], what: &str) -> Result<String, String> {
    String::from_utf8(bytes.to_vec()).map_err(|_| format!("{what} is not UTF-8"))
}

pub enum HeldLayers {
    Content(Arc<ResolvedContent>),
    Direct(Arc<ResolvedLayers>),
}

impl Deref for HeldLayers {
    type Target = ResolvedLayers;

    fn deref(&self) -> &ResolvedLayers {
        match self {
            Self::Content(content) => &content.layers,
            Self::Direct(layers) => layers,
        }
    }
}

pub enum HeldTags {
    Direct(Arc<IdeaTags>),
    FromIdeas(Arc<IdeaContent>),
    FromStaticIdeas(Arc<StaticIdeas>),
}

impl Deref for HeldTags {
    type Target = IdeaTags;

    fn deref(&self) -> &IdeaTags {
        match self {
            Self::Direct(tags) => tags,
            Self::FromIdeas(ideas) => &ideas.tags,
            Self::FromStaticIdeas(ideas) => &ideas.tags,
        }
    }
}

pub trait Holder {
    fn layers(&self) -> Result<HeldLayers, String>;
    fn tables(&self) -> Option<Tables>;
    fn localisation(&self) -> Result<Arc<Localisation>, String>;
    fn idea_tags(&self) -> Result<HeldTags, String> {
        Ok(HeldTags::FromStaticIdeas(self.static_ideas()?))
    }
    fn ideas(&self) -> Result<Arc<IdeaContent>, String>;
    fn characters(&self) -> Result<Arc<Characters>, String>;
    fn static_ideas(&self) -> Result<Arc<StaticIdeas>, String> {
        Ok(Arc::new(self.ideas()?.to_static_lookup()))
    }
    fn static_characters(&self) -> Result<Arc<StaticCharacters>, String> {
        Ok(Arc::new(self.characters()?.to_static_lookup()))
    }
    fn names(&self) -> Result<Arc<NameLists>, String>;
    fn events(&self) -> Result<Arc<LazyEvents>, String>;
    fn refused(&self, _why: &str, _token: &str) {}
    fn unread(&self, _why: &str) {}
    fn release_if_unheld(&self) {}
    fn loading_guard(&self) -> Option<content_reader_layers::content::Loading> {
        None
    }
}

fn scoped<T>(from: &dyn Holder, work: impl FnOnce() -> T) -> T {
    executable_tables::scope(from.tables(), work)
}

fn scripted<T>(from: &dyn Holder, work: impl FnOnce() -> T) -> Result<T, String> {
    scoped(from, || content_reader_script::registries().map(|_| work()))
}

fn auxiliary<T>(names: &str, table: impl FnOnce(&'static executable_tables::auxiliary::AuxiliaryTables) -> &'static engine_executable::availability::Verified<T>) -> Result<&'static T, String> {
    if !executable_tables::is_initialized() {
        return Err(format!("The recording's {names} are unavailable: it carries no executable tables"));
    }
    executable_tables::auxiliary_part(table).map_err(|withheld| format!("The recording's {names} are unavailable: {withheld}"))
}

fn category_names() -> Result<&'static [(&'static str, u64)], String> {
    auxiliary("unit category names", |tables| &tables.category_names).map(Vec::as_slice)
}

fn role_of(mask: u64) -> Result<Role, String> {
    let table = category_names()?;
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

fn idea_of<'a>(from: &dyn Holder, ideas: &'a StaticIdeas, token: &str) -> Result<Option<&'a StaticIdea>, String> {
    ideas.idea(token).map_err(|gap| {
        let why = gap.to_string();
        from.refused(&why, token);
        why
    })
}

fn advisor_of<'a>(from: &dyn Holder, characters: &'a StaticCharacters, token: &str) -> Result<Option<&'a StaticAdvisor>, String> {
    characters.advisor(token).map_err(|gap| {
        let why = gap.to_string();
        from.refused(&why, token);
        why
    })
}

pub fn officers(defines: &Defines) -> std::io::Result<Vec<String>> {
    defines.strings("NCharacter", "OFFICER_CORP_ADVISOR_ENTRIES_IN_MENU")
}

pub(crate) fn idea_category_of(category: &AuthoredCategory) -> IdeaCategory {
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
    shown: Vec<ResearchFolder>,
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
        let dlcs = layers.dlc_names().ok();
        let shown = folders
            .iter()
            .map(|folder| ResearchFolder { key: folder.key.clone(), available: dlcs.as_ref().map_or_else(|| folder.available.is_none().then_some(true), |dlcs| folder.shown(dlcs)) })
            .collect();
        Ok(Self { entries, unread, stopped, unplaced: unplaced.or(unknown_place), folders, shown })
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

pub(crate) fn resolve_folder(placed: &[String], folders: &[ResearchFolder], undecided: impl FnOnce(&str) -> String) -> Result<Option<String>, String> {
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
    leader_traits: Loaded<LeaderTraits>,
    decisions: Loaded<Decisions>,
    focuses: Loaded<StaticFocuses>,
    continuous_focuses: Loaded<StaticFocuses>,
    sprites: Loaded<SpriteSet>,
    equipment: Loaded<Arc<Equipment>>,
    sub_units: Loaded<SubUnits>,
    sub_unit_needs: Loaded<DesignerNeeds>,
    naval_orders: Loaded<BTreeMap<String, u32>>,
    special_projects: Loaded<SpecialProjects>,
    faction_upgrades: Loaded<Arc<FactionUpgrades>>,
    faction_goals: Loaded<Arc<Goals>>,
    abilities: Loaded<content_reader_abilities::abilities::AbilitySprites>,
    faction_templates: Loaded<Arc<FactionTemplates>>,
    doctrines: Loaded<Doctrines>,
    factory_buildings: Loaded<Vec<dataset::definitions::FactoryBuilding>>,
    operations: Loaded<Intelligence>,
    agency_upgrades: Loaded<Vec<dataset::definitions::AgencyUpgradeBranch>>,
    regions: Loaded<StrategicRegions>,
    provinces: Loaded<BTreeMap<u32, ProvinceDefinition>>,
    terrain: Loaded<TerrainDefinitions>,
    states: Loaded<States>,
    buildings: Loaded<Buildings>,
    ideologies: Loaded<Ideologies>,
    occupation_laws: Loaded<content_reader_politics::occupation_laws::Laws>,
    power_balances: Loaded<PowerBalances>,
    autonomy_tiers: Loaded<Arc<[String]>>,
    air_orders: Loaded<BTreeMap<String, u32>>,
    guis: RwLock<HashMap<String, Arc<OnceLock<Result<Arc<Guis>, String>>>>>,
    gui_icon_sprites: RwLock<HashMap<(String, String), Result<Option<String>, String>>>,
    medals: Loaded<Medals>,
    ace_events: Loaded<AceEvents>,
    war_names: Loaded<WarNames>,
    division_names: RwLock<Option<Result<Arc<DivisionNames>, String>>>,
    province_regions: Loaded<BTreeMap<u32, Result<u32, String>>>,
    province_states: Loaded<BTreeMap<u32, Result<u32, String>>>,
    province_terrains: Loaded<BTreeMap<u32, Result<String, String>>>,
    temperature: Loaded<Arc<replay_data::temperature::Content>>,
}

pub type WeatherReader = fn(&content_reader_layers::ResolvedLayers) -> Result<replay_data::temperature::Content, String>;

static WEATHER_READER: std::sync::OnceLock<WeatherReader> = std::sync::OnceLock::new();

const NO_WEATHER_READER: &str = "this program reads no weather content";

pub fn read_weather_with(reader: WeatherReader) {
    let _ = WEATHER_READER.set(reader);
}

impl Decoded {
    fn any_loaded(&self) -> bool {
        self.technologies.get().is_some()
            || self.defines.get().is_some()
            || self.leaders.get().is_some()
            || self.decisions.get().is_some()
            || self.focuses.get().is_some()
            || self.continuous_focuses.get().is_some()
            || self.sprites.get().is_some()
            || self.equipment.get().is_some()
            || self.sub_units.get().is_some()
            || self.sub_unit_needs.get().is_some()
            || self.naval_orders.get().is_some()
            || self.special_projects.get().is_some()
            || self.faction_upgrades.get().is_some()
            || self.faction_goals.get().is_some()
            || self.abilities.get().is_some()
            || self.faction_templates.get().is_some()
            || self.doctrines.get().is_some()
            || self.factory_buildings.get().is_some()
            || self.operations.get().is_some()
            || self.agency_upgrades.get().is_some()
            || self.regions.get().is_some()
            || self.provinces.get().is_some()
            || self.terrain.get().is_some()
            || self.states.get().is_some()
            || self.buildings.get().is_some()
            || self.ideologies.get().is_some()
            || self.occupation_laws.get().is_some()
            || self.power_balances.get().is_some()
            || self.autonomy_tiers.get().is_some()
            || self.air_orders.get().is_some()
            || !self.guis.read().unwrap_or_else(PoisonError::into_inner).is_empty()
            || self.medals.get().is_some()
            || self.ace_events.get().is_some()
            || self.war_names.get().is_some()
            || self.division_names.read().unwrap_or_else(PoisonError::into_inner).is_some()
            || self.province_regions.get().is_some()
            || self.province_states.get().is_some()
            || self.province_terrains.get().is_some()
            || self.temperature.get().is_some()
    }

    pub fn agency_upgrades(&self, from: &dyn Holder) -> Result<Vec<dataset::definitions::AgencyUpgradeBranch>, String> {
        loaded(from, &self.agency_upgrades, || {
            let layers = from.layers()?;
            let read = scripted(from, || content_reader_military::intelligence::read_agency_upgrades(&layers))?
                .map_err(|error| format!("The recording's agency upgrade definitions are unreadable: {error}"))?;
            if !read.refusals.is_empty() {
                return Err(format!("The recording's agency upgrade definitions are refused: {}", read.refusals.join("; ")));
            }
            read.branches
                .iter()
                .map(|(branch, keys)| {
                    let upgrades = keys
                        .iter()
                        .map(|key| {
                            let upgrade = read
                                .branch_definitions
                                .get(&(branch.clone(), key.clone()))
                                .ok_or_else(|| format!("Agency upgrade {branch}/{key} has no definition"))?;
                            Ok(dataset::definitions::AgencyUpgrade { key: upgrade.token.clone(), name_key: upgrade.name.clone(), sprite: upgrade.sprite.clone(), levels: upgrade.levels })
                        })
                        .collect::<Result<_, String>>()?;
                    Ok(dataset::definitions::AgencyUpgradeBranch { key: branch.clone(), upgrades })
                })
                .collect()
        })
        .cloned()
    }

    pub fn factory_buildings(&self, from: &dyn Holder) -> Result<Vec<dataset::definitions::FactoryBuilding>, String> {
        loaded(from, &self.factory_buildings, || {
            if self.buildings.get().is_none()
                && let Ok(layers) = from.layers()
                && let Ok(Some(flags)) = content_reader_key_names::buildings::read_factory_flags(&layers)
            {
                return Ok(flags
                    .into_iter()
                    .map(|(token, flags)| dataset::definitions::FactoryBuilding {
                        name_key: token,
                        military_production: flags.military(),
                        naval_production: flags.naval(),
                        general_production: flags.civilian(),
                    })
                    .collect());
            }
            let buildings = self.buildings(from)?;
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
        Ok(self.technologies(from)?.shown.clone())
    }

    pub fn idea_categories(&self, from: &dyn Holder) -> Result<IdeaCategories, String> {
        let tags = from.idea_tags()?;
        let (categories, gap) = tags.categories();
        Ok(IdeaCategories { categories: categories.iter().map(idea_category_of).collect(), gap: gap.map(ToString::to_string) })
    }

    pub fn doctrines(&self, from: &dyn Holder) -> Result<&Doctrines, String> {
        loaded(from, &self.doctrines, || {
            let layers = from.layers()?;
            scripted(from, || content_reader_military::doctrines::read(&layers))?.map_err(|error| format!("The recording's doctrine definitions are unreadable: {error}"))
        })
    }

    pub(crate) fn doctrine_icon(&self, from: &dyn Holder, presentation: Result<Option<&DoctrinePresentation>, String>, token: &str) -> Result<Option<String>, String> {
        match presentation {
            Ok(Some(pres)) if !pres.icon.is_empty() => {
                let sprite = text_of(&pres.icon, "Doctrine sprite")?;
                match self.sprites(from)?.declared(&sprite)? {
                    true => Ok(Some(sprite)),
                    false => Err(format!("doctrine {token}: sprite {sprite} is not declared in the recording's content")),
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
        loaded(from, &self.technologies, || {
            let layers = from.layers()?;
            scripted(from, || Technologies::read(&layers))?
        })
    }

    pub(crate) fn technology_icon(&self, from: &dyn Holder, token: &str) -> Result<Option<String>, String> {
        let sprite_name = format!("GFX_{token}_medium");
        self.sprites(from).and_then(|sprites| sprites.declared(&sprite_name)).map(|found| found.then_some(sprite_name))
    }

    pub fn technology_details(&self, from: &dyn Holder, token: &str, database_index: Option<u32>) -> Result<Option<TechnologyDetails>, String> {
        let index = self.technologies(from)?;
        let Some(entry) = index.lookup(token, database_index)? else {
            return Ok(None);
        };
        let folder = resolve_folder(&entry.folders, &index.shown, |_| FOLDER_BY_TRIGGER.to_owned());
        let name_key = entry.presentation.as_ref().map_err(Clone::clone).and_then(|presentation| {
            presentation.name(
                |_| Err(NAME_BY_TRIGGER.to_owned()),
                |child| {
                    let withheld = from.layers().ok().map(|layers| layers.unproven_reach()).filter(|reach| !reach.is_empty()).map(|reach| reach.catalogue(EQUIPMENT));
                    if let Some(catalogue) = &withheld {
                        catalogue.key(child)?;
                    }
                    let Some(equipment) = self.equipment(from)?.technology_child(child, Err(NAME_BY_DLC.to_owned()))? else {
                        if let Some(catalogue) = &withheld {
                            catalogue.miss()?;
                        }
                        return Ok(None);
                    };
                    equipment.name_str().map(|name| Some(name.to_owned())).map_err(|why| why.to_string())
                },
            )
        });
        Ok(Some(TechnologyDetails { name_key, folder, icon: self.technology_icon(from, token) }))
    }

    pub fn defines(&self, from: &dyn Holder) -> Result<&Defines, String> {
        loaded(from, &self.defines, || {
            let layers = from.layers()?;
            scoped(from, || content_reader_defines::defines::for_layers(&layers)).map_err(|error| format!("The recording's defines are unreadable: {error}"))
        })
    }

    pub fn leaders(&self, from: &dyn Holder) -> Result<&Leaders<String>, String> {
        loaded(from, &self.leaders, || {
            let layers = from.layers()?;
            let terrain = self.terrains(from).ok();
            let terrain_key = {
                use std::hash::{Hash as _, Hasher as _};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                if let Some(t) = terrain {
                    1u8.hash(&mut h);
                    t.categories.len().hash(&mut h);
                    for c in &t.categories {
                        c.name.hash(&mut h);
                    }
                } else {
                    0u8.hash(&mut h);
                }
                h.finish()
            };
            let terrain = |name: &str| terrain?.categories.iter().find(|category| category.name.eq_ignore_ascii_case(name.as_bytes())).and_then(|category| String::from_utf8(category.name.clone()).ok());
            scripted(from, || Leaders::<String>::load_detached_cached(&layers, content_reader_defines::defines::read, terrain_key, &terrain))?
                .map_err(|error| format!("The recording's leader definitions are unreadable: {error}"))
        })
    }

    pub fn decisions(&self, from: &dyn Holder) -> Result<&Decisions, String> {
        loaded(from, &self.decisions, || {
            let layers = from.layers()?;
            scripted(from, || content_reader_politics::decisions::read_stripped(&layers))?
                .map_err(|error| format!("The recording's decisions are unreadable: {error}"))
        })
    }

    pub(crate) fn focuses_in(&self, from: &dyn Holder, continuous: bool) -> Result<&StaticFocuses, String> {
        if continuous {
            loaded(from, &self.continuous_focuses, || {
                let layers = from.layers()?;
                scripted(from, || content_reader_focus::focus::read_static(&layers, FocusDatabase::Continuous, &content_reader_key_names::key_name_products::key_names_source(content_reader_defines::defines::read)))?
                    .map_err(|error| format!("The recording's continuous focuses are unreadable: {error}"))
            })
        } else {
            loaded(from, &self.focuses, || {
                let layers = from.layers()?;
                scripted(from, || content_reader_focus::focus::read_static(&layers, FocusDatabase::National, &content_reader_key_names::key_name_products::key_names_source(content_reader_defines::defines::read)))?
                    .map_err(|error| format!("The recording's national focuses are unreadable: {error}"))
            })
        }
    }

    pub fn sprites(&self, from: &dyn Holder) -> Result<&SpriteSet, String> {
        loaded(from, &self.sprites, || {
            let layers = from.layers()?;
            scoped(from, || content_reader_gfx::gfx::read_lazy(&layers)).map_err(|error| format!("The recording's sprite catalogue is unreadable: {error}"))
        })
    }

    pub fn equipment(&self, from: &dyn Holder) -> Result<&Arc<Equipment>, String> {
        loaded(from, &self.equipment, || {
            let layers = from.layers()?;
            let db = scripted(from, || Equipment::shared_complete(&layers, content_reader_defines::defines::read))?.map_err(|error| format!("The recording's equipment definitions are unreadable: {error}"))?;
            if let Some(why) = &db.lost {
                return Err(format!("The recording's equipment definitions are refused: {why}"));
            }
            Ok(db)
        })
    }

    pub fn sub_units(&self, from: &dyn Holder) -> Result<&SubUnits, String> {
        loaded(from, &self.sub_units, || {
            let layers = from.layers()?;
            scripted(from, || content_reader_key_names::unit_leader::sub_units(&layers))?.map_err(|error| format!("The recording's sub-unit definitions are unreadable: {error}"))
        })
    }

    fn sub_unit_needs(&self, from: &dyn Holder) -> Result<&DesignerNeeds, String> {
        loaded(from, &self.sub_unit_needs, || {
            let layers = from.layers()?;
            let equipment = self.equipment(from)?;
            scripted(from, || DesignerNeeds::read(&layers, equipment))?.map_err(|error| format!("The recording's sub-unit equipment needs are unreadable: {error}"))
        })
    }

    fn naval_orders(&self, from: &dyn Holder) -> Result<&BTreeMap<String, u32>, String> {
        loaded(from, &self.naval_orders, || {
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
        loaded(from, &self.special_projects, || {
            let layers = from.layers()?;
            scripted(from, || SpecialProjects::read(&layers))?.map_err(|error| format!("The recording's special project definitions are unreadable: {error}"))
        })
    }

    pub fn faction_upgrades(&self, from: &dyn Holder) -> Result<&Arc<FactionUpgrades>, String> {
        loaded(from, &self.faction_upgrades, || {
            let layers = from.layers()?;
            scripted(from, || content_reader_politics::faction_upgrades::cached(&layers))?.map_err(|error| format!("The recording's faction upgrade definitions are unreadable: {error}"))
        })
    }

    pub fn abilities(&self, from: &dyn Holder) -> Result<&content_reader_abilities::abilities::AbilitySprites, String> {
        loaded(from, &self.abilities, || {
            let layers = from.layers()?;
            scripted(from, || content_reader_abilities::abilities::read(&layers))?.map_err(|error| format!("The recording's abilities are unreadable: {error}"))
        })
    }

    fn bound_text(&self, from: &dyn Holder, bound: &BoundLocalization, token_of: &mut TokenOf<'_>) -> Result<String, String> {
        if bound.is_empty() {
            return Ok(String::new());
        }
        let localisation = from.localisation()?;
        content_reader_politics::faction_templates::bound_name(bound, &localisation, |name| token_of(name))
    }

    pub fn bound(&self, from: &dyn Holder, bound: &BoundLocalization, token_of: &mut TokenOf<'_>) -> Result<String, String> {
        let text = self.bound_text(from, bound, token_of)?;
        if let Some(open) = text.find('[') {
            let end = text[open..].find(']').map_or(text.len(), |at| open + at + 1);
            return Err(format!("the name holds the scripted expression {:?}, which the game evaluates for the faction and the country viewing it at the hour", &text[open..end]));
        }
        content_reader_localisation::localisation::plain_text(&text)
    }

    pub fn faction_template(&self, from: &dyn Holder, template: &str, token_of: &mut TokenOf<'_>) -> Result<Option<String>, String> {
        let templates = loaded(from, &self.faction_templates, || {
            let layers = from.layers()?;
            scripted(from, || layers.faction_templates())?
        })?;
        let Some(bound) = templates.get(template)? else { return Ok(None) };
        self.bound(from, bound, token_of).map(Some).map_err(|why| format!("Faction template {template:?}: {why}"))
    }

    pub fn idea(&self, from: &dyn Holder, token: &str) -> Result<Option<dataset::definitions::Idea>, String> {
        let ideas = from.static_ideas()?;
        Ok(idea_of(from, &ideas, token)?.map(|idea| dataset::definitions::Idea {
            name_key: idea.name.as_deref().filter(|name| !name.is_empty()).map(str::to_owned),
            law: idea.law,
            slot: ideas.group_of(idea).to_owned(),
        }))
    }

    pub fn idea_name(&self, from: &dyn Holder, query: dataset::definitions::IdeaNameQuery<'_>) -> Result<Option<dataset::definitions::IdeaName>, String> {
        let ideas = from.static_ideas()?;
        if idea_of(from, &ideas, query.token)?.is_none() {
            return Ok(None);
        }
        let names = from.names()?;
        let localisation = from.localisation()?;
        let look = CountryLook {
            name_tag: query.name_tag,
            original_or_own_tag: Ok(query.original_or_own_tag),
            cosmetic_tag: query.cosmetic_tag,
            civil_war: query.civil_war.ok_or("whether the country is in a civil war is not recorded"),
        };
        let country = IdeaCountry { tag: query.tag, slot: query.slot, look: Some(look) };
        Ok(Some(match idea_names::idea_name_static(&ideas, &names, &localisation, query.token, country)? {
            idea_names::IdeaName::Key(key) => dataset::definitions::IdeaName::Key(key),
            idea_names::IdeaName::Generated(name) => dataset::definitions::IdeaName::Generated(name),
        }))
    }

    pub fn idea_category(&self, from: &dyn Holder, slot: &str) -> Result<Option<String>, String> {
        let tags = from.idea_tags()?;
        let (categories, gap) = tags.categories();
        match categories.iter().find(|category| category.slots.iter().any(|held| held == slot)) {
            Some(category) => Ok(Some(category.name.clone())),
            None => gap.map_or(Ok(None), |gap| Err(gap.to_string())),
        }
    }

    pub fn decision(&self, from: &dyn Holder, token: &str) -> Result<Option<Decision>, String> {
        let decisions = self.decisions(from)?;
        match decisions.decision(token.as_bytes())? {
            Some(decision) => Ok(Some(Decision { category: text_of(&decision.category, "The decision's category")?, state_in_title: decision.has_state_targets || !decision.highlight_conditions.is_empty(), cost: dataset::definitions::Decision::cost_of(&decision.cost) })),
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

    pub fn define_text(&self, from: &dyn Holder, section: &str, name: &str) -> Result<String, String> {
        self.defines(from)?.text(section, name).map_err(|error| error.to_string())
    }

    pub fn static_modifier(&self, from: &dyn Holder, name: &str, effect: &str) -> Result<i64, String> {
        use content_reader_politics::static_modifiers::{self, Request};
        let layers = from.layers()?;
        let read = scripted(from, || static_modifiers::read(&layers, &[Request { modifier: name, key: effect }]))?.map_err(|error| format!("The recording's modifiers are unreadable: {error}"))?;
        read.values.into_iter().next().expect("one requested modifier").map_err(|why| format!("{}: modifier {name}: {}", why.file, why.reason))
    }

    pub fn define_numbers(&self, from: &dyn Holder, section: &str, name: &str) -> Result<Vec<f64>, String> {
        self.defines(from)?.numbers(section, name).map_err(|error| error.to_string())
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
        let requirements = self.sub_unit_needs(from)?.requirements.get(registered).map(<[_]>::to_vec).unwrap_or_default();
        let role = units.category(registered.as_bytes()).and_then(|mask| scoped(from, || role_of(mask)));
        Ok(Some(SubUnit { group, order, naval, naval_order, requirements, role }))
    }

    pub fn sub_unit_name(&self, from: &dyn Holder, index: u32) -> Result<Option<String>, String> {
        self.sub_units(from)?.name(index).transpose().map(|name| name.map(str::to_owned))
    }

    pub fn focus_details(&self, from: &dyn Holder, token: &str, continuous: bool, tag: Option<&str>) -> Result<Option<FocusDetails>, String> {
        use dataset::definitions::FocusIcon;
        let focuses = self.focuses_in(from, continuous)?;
        let Some(def) = focuses.get(token).map_err(|gap| format!("focus {token}: {gap}"))? else {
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
                    match sprites.declared(&name) {
                        Ok(true) => {
                            found = Some(name);
                            break;
                        }
                        Ok(false) => {}
                        Err(why) => {
                            sprite_err = Some(why);
                            break;
                        }
                    }
                }
                if let Some(why) = sprite_err {
                    Err(why)
                } else if let Some(name) = found {
                    Ok(FocusIcon::Sprite(name))
                } else {
                    match &def.icon {
                        StaticIcon::Chosen(chosen) => {
                            let candidate = chosen.as_deref().unwrap_or(content_reader_focus::focus::UNKNOWN_ICON);
                            match sprites.declared(candidate) {
                                Ok(true) => Ok(FocusIcon::Sprite(candidate.to_owned())),
                                Ok(false) => Err(format!("focus {token}: sprite {candidate} is not declared in the recording's content")),
                                Err(why) => Err(why),
                            }
                        }
                        StaticIcon::TriggerDependent(icons) => {
                            let fallback = icons.cases.iter().find(|case| case.trigger.as_ref().is_none_or(Vec::is_empty)).map(|case| case.key.clone());
                            Ok(FocusIcon::Scripted { fallback })
                        }
                        StaticIcon::Error(why) => Err(why.to_string()),
                    }
                }
            }
        };
        Ok(Some(FocusDetails { name_key: def.localisation(token).to_owned(), duration_fixed5, icon }))
    }

    pub fn idea_category_info(&self, from: &dyn Holder, name: &str) -> Result<Option<IdeaCategory>, String> {
        from.idea_tags()?.resolve(name).map(|found| found.map(idea_category_of)).map_err(|gap| gap.to_string())
    }

    pub fn idea_icon(&self, from: &dyn Holder, token: &str, character: Option<&str>, tag: Option<&str>) -> Result<Option<IconAsset>, String> {
        let ideas = from.static_ideas()?;
        let idea = idea_of(from, &ideas, token)?;
        let sprites = self.sprites(from)?;
        if let Some(idea) = idea {
            for name in idea.sprite_candidates(tag) {
                if sprites.declared(&name)? {
                    return Ok(Some(IconAsset::Sprite(name)));
                }
            }
            return Ok(None);
        }
        let characters = from.static_characters()?;
        let role = advisor_of(from, &characters, token).ok().flatten();
        let advisor = character.filter(|text| !text.is_empty()).or_else(|| role.map(|role| role.character.as_ref()));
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
        Ok(sprites.declared(&fallback)?.then_some(IconAsset::Sprite(fallback)))
    }

    pub fn idea_description_key(&self, from: &dyn Holder, token: &str) -> Result<Option<String>, String> {
        let ideas = from.static_ideas()?;
        let idea = idea_of(from, &ideas, token)?;
        if idea.is_none()
            && let Ok(layers) = from.layers()
        {
            let reach = layers.unproven_reach();
            if !reach.is_empty() {
                reach.catalogue(IDEAS).miss()?;
            }
        }
        let localisation = from.localisation()?;
        let base = idea.map_or(token, |idea| idea.token.as_ref());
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
        let characters = from.static_characters()?;
        let name_lookup = characters.name(script_token);
        let portrait_lookup = characters.small_portraits(script_token);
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
                for (role_idx, authored) in portraits {
                    let role = PORTRAIT_ROLES.get(usize::from(*role_idx)).copied().unwrap_or("");
                    match authored {
                        Authored::Asset(name) => {
                            resolved = match self.sprites(from).and_then(|sprites| sprites.declared(name)) {
                                Ok(true) => Ok(Some(IconAsset::Sprite(name.clone()))),
                                Ok(false) if name.starts_with("GFX_") => Err(format!("character {script_token}: portrait sprite {name} is not declared in the recording's content")),
                                Ok(false) => Ok(Some(IconAsset::Texture(name.clone()))),
                                Err(why) => Err(why),
                            };
                            break;
                        }
                        Authored::Ambiguous(names) => {
                            resolved = Err(format!("character {script_token}: small portrait ({role}) is ambiguous: {names:?}"));
                            break;
                        }
                        Authored::Unknown(cause) => {
                            resolved = Err(format!("character {script_token}: small portrait ({role}) is unknown: {cause}"));
                            break;
                        }
                        Authored::Missing => {}
                    }
                }
                resolved
            }
        };
        Ok(Some(CharacterInfo { name_key, small_portrait }))
    }

    pub fn advisor_character(&self, from: &dyn Holder, idea_token: &str) -> Result<Option<Advisor>, String> {
        let characters = from.static_characters()?;
        advisor_of(from, &characters, idea_token).map(|found| found.map(|role| Advisor { character: role.character.to_string(), slot: role.slot.to_string() }))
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
                if localisation.defines(&prefixed) {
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
                    match sprites.declared(custom) {
                        Ok(true) => Ok(Some(custom.to_owned())),
                        Ok(false) => Err(format!("project {token}: sprite {custom} is not declared in the recording's content")),
                        Err(why) => Err(why),
                    }
                } else {
                    let prefix = if token.starts_with("GFX_") { "" } else { "GFX_" };
                    let mut chosen: Result<Option<String>, String> = Ok(None);
                    if let Some(tag) = tag {
                        let candidate = format!("{prefix}{tag}_{token}");
                        match sprites.declared(&candidate) {
                            Ok(true) => chosen = Ok(Some(candidate)),
                            Ok(false) => {}
                            Err(why) => chosen = Err(why),
                        }
                    }
                    if matches!(chosen, Ok(None)) {
                        let generic = format!("{prefix}{token}");
                        match sprites.declared(&generic) {
                            Ok(true) => chosen = Ok(Some(generic)),
                            Ok(false) => match sprites.declared(PLACEHOLDER_ICON) {
                                Ok(true) => chosen = Ok(Some(PLACEHOLDER_ICON.to_owned())),
                                Ok(false) => {}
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
pub(crate) const NAME_BY_TRIGGER: &str = "This technology is named after the one equipment it unlocks, which the game's triggers choose, and the recorder does not read triggers, so the name is not recorded";
pub(crate) const NAME_BY_DLC: &str = "This technology is named after an equipment its owner's DLC unlocks, and which DLC features were on is not read from this recording, so the name is not recorded";
pub(crate) const FOLDER_BY_TRIGGER: &str = "This technology's research folder is decided by the game's triggers: it is placed in a folder whose availability trigger names a condition other than the recorded DLC set, which is not evaluated here, so the folder is not recorded";

pub(crate) struct Recorded {
    pub(crate) content: Arc<crate::content::Content>,
    decoded: RwLock<Arc<Decoded>>,
    catalogues: Mutex<std::collections::HashMap<usize, Arc<content_reader_layers::content::reach::Catalogue>>>,
}

fn building_of(building: &BuildingType) -> Building {
    Building {
        name_key: building.name.clone(),
        icon_frame: u32::try_from(building.icon_frame).ok().and_then(|frame| frame.checked_sub(1)),
        special_icon: (!building.special_icon.is_empty()).then(|| building.special_icon.clone()),
    }
}

struct LookChain<'a>(&'a [NamingLook]);

impl LookChain<'_> {
    fn look(&self, id: u32) -> Option<&NamingLook> {
        self.0.get(usize::try_from(id).ok()?)
    }
}

impl NamingRows for LookChain<'_> {
    fn appearance(&self, id: u32) -> Result<Option<NamingAppearance>, String> {
        let overlord = if self.look(id.saturating_add(1)).is_some() { i32::try_from(id.saturating_add(2)).map_err(|_| "the overlord chain is too long".to_owned())? } else { 0 };
        Ok(self.look(id).map(|look| NamingAppearance { name_tag: look.name_tag.clone(), cosmetic_tag: look.cosmetic_tag.clone(), leader_ideology: look.leader_ideology.clone(), overlord }))
    }

    fn ruling_party(&self, id: u32) -> Result<Option<Option<u32>>, String> {
        Ok(self.look(id).map(|look| look.ruling_group.as_ref().map(|_| 0)))
    }

    fn party_token(&self, id: u32, _party: u32) -> Result<Option<Vec<u8>>, String> {
        Ok(self.look(id).and_then(|look| look.ruling_group.clone()))
    }

    fn link(&self, raw: u32) -> Result<Option<u32>, String> {
        Ok(raw.checked_sub(1).filter(|&slot| self.look(slot).is_some()))
    }

    fn autonomy(&self, id: u32) -> Result<Option<Vec<u8>>, String> {
        Ok(self.look(id).and_then(|look| look.autonomy.clone()))
    }

    fn slot_tag(&self, slot: u32) -> Result<Option<Vec<u8>>, String> {
        Ok(self.look(slot).map(|look| look.tag.as_bytes().to_vec()))
    }

    fn complete(&self, _table: replay_data::rows::TableId) -> bool {
        true
    }
}

impl Decoded {
    fn read<'d, T>(&self, from: &dyn Holder, held: &'d Loaded<T>, what: &str, read: impl FnOnce(&content_reader_layers::ResolvedLayers) -> std::io::Result<T>) -> Result<&'d T, String> {
        loaded(from, held, || {
            let layers = from.layers()?;
            scripted(from, || read(&layers))?.map_err(|error| format!("The recording's {what} are unreadable: {error}"))
        })
    }

    fn goals(&self, from: &dyn Holder) -> Result<Arc<Goals>, String> {
        loaded(from, &self.faction_goals, || {
            let layers = from.layers()?;
            scripted(from, || content_reader_politics::faction_goals::cached(&layers))?
        })
        .cloned()
    }

    pub fn temperature_content(&self, from: &dyn Holder) -> Result<Arc<replay_data::temperature::Content>, String> {
        let reader = *WEATHER_READER.get().ok_or(NO_WEATHER_READER)?;
        self.read(from, &self.temperature, "weather and province layout", |layers| reader(layers).map(Arc::new).map_err(std::io::Error::other)).map(Arc::clone)
    }

    fn regions(&self, from: &dyn Holder) -> Result<&StrategicRegions, String> {
        self.read(from, &self.regions, "strategic regions", content_reader_regions::regions::read)
    }

    fn provinces(&self, from: &dyn Holder) -> Result<&BTreeMap<u32, ProvinceDefinition>, String> {
        self.read(from, &self.provinces, "province definitions", |layers| {
            let files = content_reader_map::terrain::read_default_map(layers)?;
            let definitions = content_reader_map::map::read_definitions(&layers.read(&files.file("definitions")?)?)?;
            Ok(definitions.provinces)
        })
    }

    fn terrains(&self, from: &dyn Holder) -> Result<&TerrainDefinitions, String> {
        self.read(from, &self.terrain, "terrain definitions", content_reader_map::terrain::read_definitions)
    }

    fn states(&self, from: &dyn Holder) -> Result<&States, String> {
        let defines = self.defines(from)?;
        let provinces = self.provinces(from)?;
        self.read(from, &self.states, "state definitions", |layers| content_reader_states::states::read(layers, defines, provinces, &content_reader_key_names::key_name_products::key_names_source(content_reader_defines::defines::read)).map(|(states, _)| states))
    }

    pub fn buildings(&self, from: &dyn Holder) -> Result<&Buildings, String> {
        self.read(from, &self.buildings, "building definitions", |layers| content_reader_key_names::buildings::read(layers, content_reader_defines::defines::read))
    }

    fn has_sheddable(&self) -> bool {
        !self.guis.read().unwrap_or_else(PoisonError::into_inner).is_empty()
            || self.division_names.read().unwrap_or_else(PoisonError::into_inner).is_some()
    }

    fn shed_heavy(&self) {
        self.guis.write().unwrap_or_else(PoisonError::into_inner).clear();
        self.division_names.write().unwrap_or_else(PoisonError::into_inner).take();
    }

    fn gui_window(&self, from: &dyn Holder, window: &str) -> Result<Arc<Guis>, String> {
        let cell = {
            let guard = self.guis.read().unwrap_or_else(PoisonError::into_inner);
            guard.get(window).cloned()
        }
        .unwrap_or_else(|| {
            let mut guard = self.guis.write().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(guard.entry(window.to_owned()).or_default())
        });
        cell.get_or_init(|| {
            let _loading = from.loading_guard();
            let built = (|| {
                let layers = from.layers()?;
                scripted(from, || content_reader_gui::gui::native::read_window_layers(&layers, window))?
                    .map(Arc::new)
                    .map_err(|error| format!("The recording's interface definitions are unreadable: {error}"))
            })();
            if let Err(why) = &built {
                from.unread(why);
            }
            drop(_loading);
            from.release_if_unheld();
            built
        })
        .clone()
    }

    fn medals(&self, from: &dyn Holder) -> Result<&Medals, String> {
        self.read(from, &self.medals, "medal definitions", |layers| Medals::load(layers, &|_| Some(true)))
    }

    fn ace_events(&self, from: &dyn Holder) -> Result<&AceEvents, String> {
        self.read(from, &self.ace_events, "air ace on_actions", |layers| AceEvents::load(layers, &content_reader_key_names::key_name_products::key_names_source(content_reader_defines::defines::read)))
    }

    pub fn focus(&self, from: &dyn Holder, token: &str) -> Result<Option<dataset::definitions::Focus>, String> {
        let focuses = self.focuses_in(from, false)?;
        let focus = focuses.get(token).map_err(|gap| format!("focus {token}: {gap}"))?;
        Ok(focus.map(|focus| dataset::definitions::Focus { name_key: focus.localisation(token).to_owned() }))
    }

    pub fn faction_goal(&self, from: &dyn Holder, goal: &str, token_of: &mut TokenOf<'_>) -> Result<Option<Goal>, String> {
        let goals = self.goals(from)?;
        let Some(definition) = goals.get(goal)? else { return Ok(None) };
        let name = self.bound(from, &definition.name, token_of).map_err(|why| format!("Faction goal {goal:?}: {why}"));
        let term = definition.category.as_deref().map(|term| text_of(term, "The faction goal's term")).transpose()?;
        Ok(Some(Goal { name, term }))
    }

    pub fn faction_goal_details(&self, from: &dyn Holder, goal: &str, token_of: &mut TokenOf<'_>) -> Result<Option<FactionGoalDetails>, String> {
        let goals = self.goals(from)?;
        let Some(definition) = goals.get(goal)? else { return Ok(None) };
        let name = self.bound(from, &definition.name, token_of).map_err(|why| format!("Faction goal {goal:?}: {why}"));
        let raw = self.bound_text(from, &definition.description, token_of).map_err(|why| format!("Faction goal {goal:?} description: {why}"));
        let description_scripted = raw.as_ref().is_ok_and(|text| content_reader_localisation::localisation::scripted(text, content_reader_localisation::localisation::View::Scripted, false).is_err());
        let description = match raw {
            Ok(text) if description_scripted => Ok(Some(text)),
            Ok(text) => content_reader_localisation::localisation::plain_text(&text).map(|text| (!text.is_empty()).then_some(text)).map_err(|why| format!("Faction goal {goal:?} description: the text holds {why}")),
            Err(why) => Err(why),
        };
        let term = definition.category.as_deref().map(|term| text_of(term, "The faction goal's term")).transpose()?;
        let term_name = term.as_deref().and_then(|category| {
            let key = category.to_ascii_uppercase();
            let localisation = from.localisation().ok()?;
            localisation.get(&key)?;
            content_reader_localisation::localisation::localised(&localisation, &key, content_reader_localisation::localisation::View::Plain).ok().filter(|name| !name.is_empty())
        });
        Ok(Some(FactionGoalDetails { name, description, description_scripted, term, term_name }))
    }

    pub fn faction_goal_icon(&self, from: &dyn Holder, goal: &str) -> Result<Option<String>, String> {
        let goals = self.goals(from)?;
        let Some(definition) = goals.get(goal)? else { return Ok(None) };
        let Some(group) = definition.group.as_deref() else {
            return Err(format!("Faction goal {goal:?} artwork: group is not authored"));
        };
        let group = text_of(group, "Faction goal artwork group")?;
        let sprite = format!("GFX_{group}");
        match self.sprites(from)?.declared(&sprite)? {
            true => Ok(Some(sprite)),
            false => Err(format!("Faction goal {goal:?} artwork: sprite {sprite} is not declared in the recording's content")),
        }
    }

    fn leader_traits(&self, from: &dyn Holder) -> Result<&LeaderTraits, String> {
        if let Some(Ok(leaders)) = self.leaders.get() {
            return Ok(&leaders.traits);
        }
        self.read(from, &self.leader_traits, "unit leader traits", LeaderTraits::registered)
    }

    pub fn leader_trait(&self, from: &dyn Holder, ordinal: u32) -> Result<Option<LeaderTrait>, String> {
        let traits = self.leader_traits(from)?;
        let Some(token) = traits.by_ordinal(ordinal) else { return Ok(None) };
        let sprite = traits.assignment_sprite(token).map_err(str::to_owned)?;
        Ok(Some(LeaderTrait { token: token.to_owned(), sprite }))
    }

    pub fn leader_trait_values(&self, from: &dyn Holder) -> Result<Vec<LeaderTraitValues>, String> {
        self.terrains(from).map_err(|why| format!("Commander trait terrain blocks cannot be told from modifiers: {why}"))?;
        let traits = &self.leaders(from)?.traits;
        Ok(traits
            .spellings()
            .filter_map(|token| traits.get(token).map(|effects| (token, effects)))
            .map(|(token, effects)| {
                let refused = effects
                    .unsupported
                    .first()
                    .cloned()
                    .or_else(|| effects.conditions.first().map(|condition| format!("The trait's values depend on the game's modifier registry: {condition}")));
                LeaderTraitValues {
                    token: token.to_owned(),
                    trait_type: effects.trait_type.clone(),
                    sprite: traits.assignment_sprite(token).ok().flatten(),
                    override_tooltips: effects.override_tooltips.clone(),
                    custom_tooltips: effects.custom_tooltips.clone(),
                    blocks: effects.blocks.each_ref().map(modifier_block),
                    adjusters: effects.adjusters.iter().map(stat_adjuster).collect(),
                    sub_units: effects.sub_units.iter().map(|entry| SubUnitValues { adjuster: stat_adjuster(&entry.adjuster), block: modifier_block(&entry.block) }).collect(),
                    skills: TRAIT_SKILLS.map(|(name, slot)| (name, effects.skills[slot])),
                    proximity_offset: effects.proximity_offset,
                    experience_factors: effects.experience_factors.iter().map(|(name, value)| ModifierAmount { name: name.clone(), value: *value }).collect(),
                    refused,
                }
            })
            .collect())
    }

    pub fn leader_skill_values(&self, from: &dyn Holder) -> Result<Vec<LeaderSkillValues>, String> {
        let skills = &self.leaders(from)?.skills;
        if let Some(condition) = skills.component_conditions().first() {
            return Err(format!("Commander skill levels depend on the game's modifier registry: {condition}"));
        }
        let components = skills.components().map_err(|why| format!("Commander skill levels are unsupported: {why}: {}", skills.warnings().join("; ")))?;
        Ok(components
            .map(|(component, category, level, modifiers)| LeaderSkillValues { category, skill: skill_name(component), level, block: modifier_block(modifiers) })
            .collect())
    }

    pub fn leader_trait_name_key(&self, from: &dyn Holder, token: &str, tag: &str) -> Result<Option<String>, String> {
        let traits = self.leader_traits(from)?;
        let localisation = from.localisation()?;
        traits.name_key(token, tag, |key| localisation.defines(key)).map_err(str::to_owned)
    }

    pub fn operation(&self, from: &dyn Holder, token: &str) -> Result<Option<Operation>, String> {
        let operations = self.read(from, &self.operations, "operations", content_reader_military::intelligence::read)?;
        Ok(operations.operation(token)?.map(|operation| Operation { name_key: operation.name.clone(), icon: Some(operation.map_icon.clone()).filter(|icon| !icon.is_empty()) }))
    }

    pub fn strategic_region(&self, from: &dyn Holder, id: u32) -> Result<Option<StrategicRegion>, String> {
        let regions = self.regions(from)?;
        let Some(region) = regions.regions.get(&id) else { return Ok(None) };
        let sea = self.provinces(from).map(|provinces| region.provinces.iter().any(|province| provinces.get(province).is_some_and(|definition| definition.kind == ProvinceKind::Sea)));
        Ok(Some(StrategicRegion { name_key: region.name_key.clone(), sea, naval_terrain: region.naval_terrain.clone() }))
    }

    pub fn strategic_region_empty(&self, from: &dyn Holder, id: u32) -> Result<bool, String> {
        Ok(self.regions(from)?.regions.get(&id).is_some_and(|region| region.provinces.is_empty()))
    }

    pub fn terrain(&self, from: &dyn Holder, name: &str) -> Result<Option<Terrain>, String> {
        let terrain = self.terrains(from)?;
        Ok(terrain.category(name.as_bytes()).map(|at| Terrain { minimum_seazone_dominance: terrain.categories[at].minimum_seazone_dominance }))
    }

    pub fn state(&self, from: &dyn Holder, id: u32) -> Result<Option<State>, String> {
        Ok(self.states(from)?.get(id).map(|state| State { name_key: state.name_key.clone() }))
    }

    pub fn building(&self, from: &dyn Holder, token: &str) -> Result<Option<Building>, String> {
        Ok(self.buildings(from)?.by_token(token).map_err(|error| error.to_string())?.map(building_of))
    }

    pub fn building_types(&self, from: &dyn Holder) -> Result<Vec<(String, Building)>, String> {
        let buildings = self.buildings(from)?;
        let mut seen = std::collections::BTreeSet::new();
        let mut out = Vec::with_capacity(buildings.types.len());
        for token in &buildings.declaration_order {
            let key = token.to_ascii_lowercase();
            if !seen.contains(&key)
                && let Some(building) = buildings.types.get(token)
            {
                out.push((key.clone(), building_of(building)));
                seen.insert(key);
            }
        }
        Ok(out)
    }

    pub fn sprite(&self, from: &dyn Holder, name: &str) -> Result<Option<Sprite>, String> {
        Ok(self.sprites(from)?.find(name)?.map(|sprite| Sprite { texture: sprite.texture.clone(), frames: sprite.frames }))
    }

    pub fn sprite_declared(&self, from: &dyn Holder, name: &str) -> Result<bool, String> {
        self.sprites(from)?.declared(name)
    }

    pub fn occupation_law(&self, from: &dyn Holder, token: &str) -> Result<Option<dataset::definitions::OccupationLaw>, String> {
        use content_reader_script::triggers::{decided_by, dlc};
        use dataset::definitions::Admission;
        let laws = self.read(from, &self.occupation_laws, "occupation laws", content_reader_politics::occupation_laws::read)?;
        let Some(law) = laws.definitions.get(token) else { return Ok(None) };
        if law.visible.is_empty() && law.available.is_empty() {
            return Ok(Some(dataset::definitions::OccupationLaw { admission: Admission::Always(true) }));
        }
        let (Ok(dlcs), Ok(ideologies)) = (from.layers()?.dlc_names(), self.read(from, &self.ideologies, "ideology definitions", |layers| content_reader_key_names::ideologies::read(layers).map(|(ideologies, _)| ideologies))) else {
            return Ok(Some(dataset::definitions::OccupationLaw { admission: Admission::Undecided }));
        };
        let admitted = |government: &str| {
            let leaf = |item: &content_reader_parser::parser::Item| match dlc(item, &dlcs) {
                Some(owned) => Some(owned),
                None if item.keyword_is("has_government") => item.value.c_str().ok().map(|group| group.eq_ignore_ascii_case(government)),
                None => None,
            };
            let decide = |items: &[content_reader_parser::parser::Item]| if items.is_empty() { Some(true) } else { decided_by(items, &leaf) };
            match (decide(&law.visible), decide(&law.available)) {
                (Some(false), _) | (_, Some(false)) => Some(false),
                (Some(true), Some(true)) => Some(true),
                _ => None,
            }
        };
        let (groups, _) = ideologies.groups();
        if groups.is_empty() {
            return Ok(Some(dataset::definitions::OccupationLaw { admission: Admission::Undecided }));
        }
        let decided: Option<Vec<(String, bool)>> = groups.iter().map(|group| admitted(&group.token).map(|yes| (group.token.clone(), yes))).collect();
        let admission = match decided {
            None => Admission::Undecided,
            Some(decided) if decided.iter().all(|(_, yes)| *yes) => Admission::Always(true),
            Some(decided) if decided.iter().all(|(_, yes)| !*yes) => Admission::Always(false),
            Some(decided) => Admission::Governments(decided.into_iter().filter(|(_, yes)| *yes).map(|(group, _)| group).collect()),
        };
        Ok(Some(dataset::definitions::OccupationLaw { admission }))
    }

    pub fn ideology(&self, from: &dyn Holder, token: &str) -> Result<Option<Ideology>, String> {
        let ideologies = self.read(from, &self.ideologies, "ideology definitions", |layers| content_reader_key_names::ideologies::read(layers).map(|(ideologies, _)| ideologies))?;
        let Some(group) = ideologies.get(token).map_err(|gap| format!("Ideology {token}: {gap}"))? else { return Ok(None) };
        let (groups, _) = ideologies.groups();
        let order = groups.iter().position(|candidate| candidate.token.eq_ignore_ascii_case(&group.token)).and_then(|at| u32::try_from(at).ok()).unwrap_or(u32::MAX);
        let color = group
            .color
            .as_ref()
            .map(|rgba| {
                let byte = |channel: f32| (channel.clamp(0.0, 1.0) * 255.0).round() as u8;
                [byte(rgba[0]), byte(rgba[1]), byte(rgba[2])]
            })
            .map_err(Clone::clone);
        Ok(Some(Ideology { name_key: group.token.clone(), color, order }))
    }

    pub fn autonomy_tiers(&self, from: &dyn Holder) -> Result<Arc<[String]>, String> {
        let tiers = self.read(from, &self.autonomy_tiers, "autonomy level definitions", |layers| {
            let (states, _) = content_reader_politics::autonomy::read(layers)?;
            let order = states.ordered();
            Ok(order.placed.iter().chain(&order.unplaced).map(|state| state.id.clone()).collect())
        })?;
        Ok(Arc::clone(tiers))
    }

    pub fn power_balance(&self, from: &dyn Holder, token: &str) -> Result<Option<PowerBalance>, String> {
        let balances = self.read(from, &self.power_balances, "power balance definitions", content_reader_politics::power_balance::read_descriptions)?;
        let Some(def) = balances.definition(token.as_bytes()) else { return Ok(None) };
        let side = |bytes: &[u8], what: &str| if bytes.is_empty() { Ok(None) } else { text_of(bytes, what).map(Some) };
        let left = side(&def.left, "The power balance's left side")?;
        let right = side(&def.right, "The power balance's right side")?;
        let ranges = balances
            .ranges(token.as_bytes())
            .unwrap_or_default()
            .iter()
            .map(|range| {
                let id = if range.id.is_empty() { String::new() } else { text_of(&range.id, "The power balance range's id")? };
                Ok::<_, String>(PowerBalanceRange { id, min: range.min, max: range.max })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Some(PowerBalance { left, right, ranges }))
    }

    pub fn equipment_archetype(&self, from: &dyn Holder, token: &str) -> Result<Option<String>, String> {
        match content_reader_key_names::unit_leader::needs::archetype(self.equipment(from)?, token) {
            Some(result) => result.map(Some).map_err(|error| error.to_string()),
            None => Ok(None),
        }
    }

    pub fn equipment_category(&self, from: &dyn Holder, token: &str) -> Result<Option<String>, String> {
        let equipment = self.equipment(from)?;
        let Some(mut at) = equipment.get(token) else { return Err(format!("Equipment type {token} is not in the recording's equipment definitions")) };
        for _ in 0..=equipment.equipment.len() {
            let kind = &equipment.equipment[at];
            if !kind.interface_category.is_empty() {
                return text_of(&kind.interface_category, "The equipment type's production category").map(Some);
            }
            match kind.archetype {
                Some(archetype) if !kind.is_archetype && archetype != at => at = archetype,
                _ => return Ok(None),
            }
        }
        Err(format!("Equipment type {token}'s archetypes form a loop"))
    }

    pub fn equipment_stat(&self, from: &dyn Holder, index: u32) -> Result<Option<dataset::definitions::EquipmentStat>, String> {
        scoped(from, || {
            let table = auxiliary("equipment stat names", |tables| &tables.stat_metadata)?;
            Ok(table.get(index as usize).map(|&(keyword, label_key, higher_is_better)| dataset::definitions::EquipmentStat { keyword: keyword.to_owned(), label_key: label_key.to_owned(), higher_is_better }))
        })
    }

    pub fn equipment_rank(&self, from: &dyn Holder, query: &dataset::definitions::EquipmentRankQuery<'_>) -> Result<Option<dataset::definitions::EquipmentRank>, String> {
        use content_reader_key_names::equipment::{Assignment, modular_categories};
        let db = self.equipment(from)?;
        let Some(at) = db.get(query.equipment) else { return Ok(None) };
        let equipment = &db.equipment[at];
        scoped(from, || {
            let modular = !equipment.module_slots.is_empty() && db.category(equipment) & modular_categories(query.dlc_mask)? != 0;
            let in_plane_family = |index: usize| db.category(&db.equipment[index]) & engine_executable::native_values::equipment_type::PLANE_MASK != 0;
            let plane = in_plane_family(at) || equipment.archetype.is_some_and(in_plane_family);
            let assignments: Vec<Assignment<'_>> = query.modules.iter().map(|&(slot, module, active)| Assignment { slot: slot.as_bytes(), module: module.as_bytes(), active }).collect();
            let validity = db.validate_modules(equipment, &assignments)?;
            Ok(Some(dataset::definitions::EquipmentRank { depth: equipment.depth, modular, plane, failures: validity.failures }))
        })
    }

    pub fn unit_category_mask(&self, from: &dyn Holder, name: &str) -> Result<Option<u64>, String> {
        scoped(from, || {
            let table = category_names()?;
            Ok(table.iter().find(|(key, _)| name.eq_ignore_ascii_case(key)).map(|&(_, mask)| mask))
        })
    }

    pub fn equipment_reworkable(&self, from: &dyn Holder, token: &str, target: dataset::definitions::ReworkTarget) -> Result<Option<bool>, String> {
        let db = self.equipment(from)?;
        scoped(from, || db.reworkable(token, target))
    }

    pub fn air_archetype_order(&self, from: &dyn Holder, archetype: &str) -> Result<Option<u32>, String> {
        use content_reader_key_names::unit_leader::AirWings as _;
        let orders = loaded(from, &self.air_orders, || {
            let units = self.sub_units(from)?;
            if let Some(gap) = units.gap() {
                return Err(format!("The recording's sub-unit content order is uncertain: {gap}"));
            }
            let equipment = self.equipment(from)?;
            let mut orders = BTreeMap::new();
            let mut next = 0u32;
            for unit in units.in_content_order() {
                if !units.air_wing_sizes(unit, equipment).is_ok_and(|sizes| sizes.iter().any(|&size| size != 0)) {
                    continue;
                }
                let Some(required) = units.air_wing(unit).ok().and_then(|wing| wing.first_requirement.as_ref()) else { continue };
                let Some(at) = equipment.get(required) else { continue };
                let archetype = if equipment.equipment[at].is_archetype {
                    at
                } else {
                    let Some(archetype) = equipment.equipment[at].archetype else { continue };
                    archetype
                };
                if let Ok(name) = equipment.equipment[archetype].name_str() {
                    orders.entry(name.to_ascii_lowercase()).or_insert_with(|| {
                        let ordinal = next;
                        next = next.saturating_add(1);
                        ordinal
                    });
                }
            }
            Ok(orders)
        })?;
        Ok(orders.get(&archetype.to_ascii_lowercase()).copied())
    }

    fn division_counter(&self, from: &dyn Holder, archetype: &str, sprites: &SpriteSet) -> Result<Option<String>, String> {
        let Ok(needs) = self.sub_unit_needs(from) else { return Ok(None) };
        let counters = needs.counters_for(archetype);
        if counters.is_empty() {
            return Ok(None);
        }
        let units = self.sub_units(from)?;
        let mut best = None;
        let mut selected = None;
        for counter in counters {
            let Some(group) = units.group(counter.unit.as_bytes())? else { continue };
            let mut found = None;
            for sprite in counter_sprites(&counter.unit, &counter.sprite) {
                if sprites.declared(&sprite)? {
                    found = Some(sprite);
                    break;
                }
            }
            let Some(sprite) = found else { continue };
            let line = units.support(counter.unit.as_bytes()) == Ok(false);
            let rank = (line, counter.unit.eq_ignore_ascii_case(group), counter.unit.eq_ignore_ascii_case(&counter.sprite));
            if Some(rank) > best {
                best = Some(rank);
                selected = Some(sprite);
            } else if Some(rank) == best && selected.as_ref() != Some(&sprite) {
                selected = None;
            }
        }
        Ok(selected)
    }

    pub fn equipment_type_icon(&self, from: &dyn Holder, archetype: &str, tag: Option<&str>) -> Result<Option<String>, String> {
        let sprites = self.sprites(from)?;
        if let Some(found) = self.division_counter(from, archetype, sprites)? {
            return Ok(Some(found));
        }
        if let Some(tag) = tag.filter(|tag| !tag.is_empty()) {
            let candidate = format!("GFX_{tag}_{archetype}_medium");
            if sprites.declared(&candidate)? {
                return Ok(Some(candidate));
            }
        }
        for candidate in [
            format!("GFX_{archetype}_medium"),
            format!("GFX_archetype_{archetype}_medium"),
            format!("GFX_military_industrial_organization_{archetype}"),
        ] {
            if sprites.declared(&candidate)? {
                return Ok(Some(candidate));
            }
        }
        Ok(None)
    }

    pub fn gui_button_tooltip(&self, from: &dyn Holder, window: &str, button: &str) -> Result<Option<String>, String> {
        let mut warnings = Vec::new();
        let guis = self.gui_window(from, window)?;
        content_reader_gui::gui::native::window_button_tooltip(&guis, window, button, &mut warnings).map(Some).map_err(|error| error.to_string())
    }

    pub fn gui_icon_sprite(&self, from: &dyn Holder, window: &str, icon: &str) -> Result<Option<String>, String> {
        {
            let guard = self.gui_icon_sprites.read().unwrap_or_else(PoisonError::into_inner);
            if let Some(found) = guard.get(&(window.to_owned(), icon.to_owned())) {
                return found.clone();
            }
        }
        let mut cache_hit: Option<Result<Option<String>, String>> = None;
        if let Ok(layers) = from.layers() {
            let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
            hasher.update_str("gui_icon_sprite/v1");
            hasher.update_recorded(&layers);
            hasher.update_str(window);
            hasher.update_str(icon);
            let key = hasher.finish();
            let loaded_res: std::io::Result<Result<Option<String>, String>> = layers.cached_serde_lazy("gui", "window_icon", 1, key, |_| {
                let mut warnings = Vec::new();
                let res = self
                    .gui_window(from, window)
                    .and_then(|guis| content_reader_gui::gui::native::window_icon_sprite(&guis, window, icon, &mut warnings).map(Some).map_err(|error| error.to_string()));
                Ok(res)
            });
            if let Ok(res) = loaded_res {
                cache_hit = Some(res);
            }
        }
        let out = match cache_hit {
            Some(res) => res,
            None => {
                let mut warnings = Vec::new();
                let guis = self.gui_window(from, window)?;
                content_reader_gui::gui::native::window_icon_sprite(&guis, window, icon, &mut warnings).map(Some).map_err(|error| error.to_string())
            }
        };
        let mut guard = self.gui_icon_sprites.write().unwrap_or_else(PoisonError::into_inner);
        guard.entry((window.to_owned(), icon.to_owned())).or_insert(out).clone()
    }

    pub fn decision_name_key(&self, from: &dyn Holder, token: &str, tag: &str, cosmetic: &str, ruling_group: &str) -> Result<Option<String>, String> {
        let Some(decision) = self.decisions(from)?.decision(token.as_bytes())? else { return Ok(None) };
        let localisation = from.localisation()?;
        decision.name_key(tag, cosmetic, ruling_group, |key| localisation.defines(key)).map(Some)
    }

    pub fn decision_icon(&self, from: &dyn Holder, token: &str) -> Result<Option<String>, String> {
        let Some(definition) = self.decisions(from)?.decision(token.as_bytes())? else { return Ok(None) };
        let selected: Result<Option<&str>, String> = match (&definition.icon_refusal, definition.icons.as_slice()) {
            (Some(reason), _) => Err(reason.clone()),
            (None, []) => Ok(None),
            (None, [one]) => Ok(Some(one.text.as_str())),
            (None, _) => Err("its icon is chosen by triggers whose historical inputs the recording does not hold".to_owned()),
        };
        let candidates = match &selected {
            Ok(chosen) => definition.sprite_candidates(*chosen)?,
            Err(_) => definition.sprite_candidates(None)?.into_iter().take(1).collect(),
        };
        let sprites = self.sprites(from)?;
        for name in &candidates {
            if sprites.declared(name)? {
                return Ok(Some(name.clone()));
            }
        }
        Err(selected.err().unwrap_or_else(|| format!("no sprite of {} is declared in the recording's content", candidates.join(", "))))
    }

    pub fn event(&self, from: &dyn Holder, token: &str) -> Result<Option<Event>, String> {
        let events = from.events()?;
        let found = scripted(from, || events.get(token.as_bytes()))??;
        if let Some(reason) = &found.refused {
            return Err(reason.clone());
        }
        let key_text = |key: Result<Option<&[u8]>, String>, what: &str| match key {
            Ok(None) => Ok(None),
            Ok(Some(bytes)) => text_of(bytes, what).map(Some),
            Err(why) => Err(why),
        };
        let title_key = key_text(found.sole_title_key(), &format!("Event {token} title localisation key"));
        let description_key = key_text(found.sole_description_key(), &format!("Event {token} description localisation key"));
        let picture = if found.picture.is_empty() {
            Ok(None)
        } else {
            text_of(&found.picture, &format!("Event {token} picture key")).and_then(|picture| match self.sprites(from).and_then(|sprites| sprites.declared(&picture)) {
                Ok(true) => Ok(Some(picture)),
                Ok(false) => Err(format!("Event {token}: picture {picture} is undeclared")),
                Err(why) => Err(why),
            })
        };
        let option_keys = found
            .option_names
            .iter()
            .enumerate()
            .map(|(ordinal, bytes)| if bytes.is_empty() { Ok(None) } else { text_of(bytes, &format!("Event {token} option {ordinal} localisation key")).map(Some) })
            .collect();
        Ok(Some(Event { title_key, description_key, picture, option_keys, hidden: found.hidden }))
    }

    pub fn event_hidden(&self, from: &dyn Holder, token: &str) -> Result<bool, String> {
        let events = from.events()?;
        if let Some(cached) = events.try_is_hidden_cached(token.as_bytes()) {
            return cached;
        }
        scripted(from, || events.is_hidden(token.as_bytes()))?
    }

    pub fn ace_event(&self, from: &dyn Holder, token: &str) -> Result<bool, String> {
        let aces = self.ace_events(from)?;
        match aces.refusals.first() {
            Some(why) => Err(format!("The recording's air ace on_actions are refused: {why}")),
            None => Ok(aces.holds(token)),
        }
    }

    pub fn medal(&self, from: &dyn Holder, ordinal: i32, token: &str) -> Result<Option<Medal>, String> {
        let medals = self.medals(from)?;
        if let Some(why) = medals.refusals.first() {
            return Err(why.clone());
        }
        let target = content_reader_parser::parser::c_string(token.as_bytes());
        let Some(definition) = ordinal.checked_sub(1).and_then(|at| usize::try_from(at).ok()).and_then(|at| medals.definitions.get(at)).filter(|medal| medal.name.eq_ignore_ascii_case(target)) else {
            return Ok(None);
        };
        let icon = match definition.icon.as_deref().filter(|icon| !icon.is_empty()) {
            Some(bytes) => Some(text_of(bytes, "The medal's icon")?),
            None => None,
        };
        Ok(Some(Medal { icon, frame: definition.frame.unwrap_or(1).saturating_sub(1) }))
    }

    pub fn country_name_with(&self, from: &dyn Holder, chain: &[NamingLook], suffix: &str) -> Result<String, String> {
        if chain.is_empty() {
            return Err("No country is named".to_owned());
        }
        let rows = LookChain(chain);
        let mut operands = BTreeMap::new();
        for (slot, look) in (0_u32..).zip(chain) {
            operands.insert(slot, naming_operands(&rows, slot, look.tag.as_bytes()));
        }
        let localisation = from.localisation()?;
        CountryNames::of_operands(&localisation, operands).name_with(0, suffix)
    }

    pub fn war_goal_name_prefix(&self, from: &dyn Holder, goal_type: &str) -> Result<String, String> {
        let names = loaded(from, &self.war_names, || {
            let layers = from.layers()?;
            scripted(from, || content_reader_wargoals::wargoals::read_names(&layers, &content_reader_key_names::key_name_products::key_names_source(content_reader_defines::defines::read)))?.map_err(|error| error.to_string())
        })?;
        names.prefix(goal_type).map(str::to_owned)
    }

    pub fn division_name_group(&self, from: &dyn Holder, group: &[u8], order: i32, ordered: bool) -> Result<String, String> {
        let names = if let Some(found) = self.division_names.read().unwrap_or_else(PoisonError::into_inner).as_ref() {
            found.clone()?
        } else {
            let _loading = from.loading_guard();
            let built = (|| {
                let layers = from.layers()?;
                scripted(from, || content_reader_division_names::division_names::read_directories::<String>(&layers, &content_reader_division_names::division_names::DIRECTORIES, &content_reader_key_names::key_name_products::key_names_source(content_reader_defines::defines::read)))?
                    .map(|(database, _)| Arc::new(database))
                    .map_err(|error| format!("Division name groups unavailable: {error}"))
            })();
            drop(_loading);
            from.release_if_unheld();
            let mut slot = self.division_names.write().unwrap_or_else(PoisonError::into_inner);
            slot.get_or_insert(built).clone()?
        };
        let name = names.resolve(group, order, ordered).map_err(|why| why.to_string())?;
        content_reader_localisation::localisation::plain_text(&name)
    }

    pub fn province_strategic_region(&self, from: &dyn Holder, province: u32) -> Result<Option<u32>, String> {
        let by_province = loaded(from, &self.province_regions, || {
            let mut by_province = BTreeMap::new();
            for (&id, region) in &self.regions(from)?.regions {
                for province in region.native_provinces(|_| true) {
                    if by_province.insert(province, Ok(id)).is_some() {
                        by_province.insert(province, Err(format!("Province {province} belongs to multiple content strategic regions")));
                    }
                }
            }
            Ok(by_province)
        })?;
        by_province.get(&province).cloned().transpose()
    }

    pub fn province_state(&self, from: &dyn Holder, province: u32) -> Result<Option<u32>, String> {
        let by_province = loaded(from, &self.province_states, || {
            let mut by_province = BTreeMap::new();
            for (&id, state) in self.states(from)?.definitions() {
                let mut seen = std::collections::BTreeSet::new();
                for &province in &state.provinces {
                    if !seen.insert(province) {
                        continue;
                    }
                    if by_province.insert(province, Ok(id)).is_some() {
                        by_province.insert(province, Err(format!("Province {province} belongs to multiple content states")));
                    }
                }
            }
            Ok(by_province)
        })?;
        by_province.get(&province).cloned().transpose()
    }

    pub fn province_terrain(&self, from: &dyn Holder, province: u32) -> Result<Option<String>, String> {
        let by_province = loaded(from, &self.province_terrains, || {
            let layers = from.layers()?;
            scripted(from, || {
                let (definitions, map) = content_reader_map::terrain::read(&layers)?;
                let provinces = content_reader_map::map::province_terrains(&layers.read(&map.file("definitions")?)?)?;
                let categories: Vec<Vec<u8>> = definitions.categories.into_iter().map(|category| category.name).collect();
                let mut by_province = BTreeMap::new();
                for (province, raw) in provinces {
                    let entry = match categories.iter().find(|category| category.eq_ignore_ascii_case(&raw)) {
                        Some(category) => Ok(String::from_utf8_lossy(category).into_owned()),
                        None => Err(format!("province {province}: content terrain category {} is absent", String::from_utf8_lossy(&raw))),
                    };
                    by_province.insert(province, entry);
                }
                Ok::<_, std::io::Error>(by_province)
            })?
            .map_err(|error| format!("Land terrain unavailable: {error}"))
        })?;
        by_province.get(&province).cloned().transpose()
    }

    pub fn doctrine_grand(&self, from: &dyn Holder, token: &str) -> Result<Option<DoctrineChoice>, String> {
        let db = self.doctrines(from)?;
        let name = db.name(0, token.as_bytes());
        let presentation = db.presentation(0, token.as_bytes());
        if matches!((&name, &presentation), (Ok(None), Ok(None))) {
            return Ok(None);
        }
        let name_key = match name {
            Ok(Some(entry)) if !entry.value.is_empty() => text_of(&entry.value, "Grand doctrine name key").map(Some),
            Ok(_) => Ok(None),
            Err(why) => Err(why),
        };
        let icon = self.doctrine_icon(from, presentation, token);
        Ok(Some(DoctrineChoice { name_key, icon }))
    }

    pub fn doctrine_track_name_key(&self, from: &dyn Holder, grand_token: &str, track_ordinal: usize) -> Result<Option<String>, String> {
        let db = self.doctrines(from)?;
        let _ = db.presentation(0, grand_token.as_bytes())?;
        let key = content_reader_parser::tokens::Token::c_str(grand_token.as_bytes());
        let Some(grand) = db.tactic_sources.grand.get(&key) else { return Ok(None) };
        let Some(track_token) = grand.tracks.get(track_ordinal) else { return Ok(None) };
        let Some(name) = db.tracks.get(track_token) else { return Ok(None) };
        if let Some(why) = &name.refusal {
            return Err(why.clone());
        }
        if name.value.is_empty() {
            return Ok(None);
        }
        text_of(&name.value, "Doctrine track name key").map(Some)
    }

    pub fn doctrine_sub(&self, from: &dyn Holder, token: &str) -> Result<Option<DoctrineSubInfo>, String> {
        let db = self.doctrines(from)?;
        let name = db.name(1, token.as_bytes());
        let presentation = db.presentation(1, token.as_bytes());
        let source = db.tactic_sources.sub.get(&content_reader_parser::tokens::Token::c_str(token.as_bytes()));
        if matches!((&name, &presentation, source), (Ok(None), Ok(None), None)) {
            return Ok(None);
        }
        let name_key = match name {
            Ok(Some(entry)) if !entry.value.is_empty() => text_of(&entry.value, "Subdoctrine name key").map(Some),
            Ok(_) => Ok(None),
            Err(why) => Err(why),
        };
        let icon = self.doctrine_icon(from, presentation, token);
        let rewards = match source {
            None => Err("The subdoctrine's rewards are not in the content".to_owned()),
            Some(source) => {
                let default_reward = self.defines(from).and_then(|defines| defines.fixed5("NDoctrines", "DEFAULT_REWARD_MASTERY").map_err(|error| error.to_string()));
                let mut list = Vec::with_capacity(source.rewards.len());
                for reward in &source.rewards {
                    let reward_token = text_of(content_reader_parser::parser::c_string(&reward.token), "Doctrine reward token")?;
                    let sub_clean = text_of(content_reader_parser::parser::c_string(token.as_bytes()), "Subdoctrine token")?;
                    let threshold_fixed5 = if reward.mastery == 0 { default_reward.clone() } else { Ok(reward.mastery) };
                    list.push(DoctrineReward { name_key: format!("{sub_clean}_{reward_token}"), token: reward_token, threshold_fixed5 });
                }
                Ok(list)
            }
        };
        Ok(Some(DoctrineSubInfo { choice: DoctrineChoice { name_key, icon }, rewards }))
    }

    pub fn faction_upgrade_name_key(&self, from: &dyn Holder, token: &str) -> Result<Option<String>, String> {
        let name = self.faction_upgrades(from)?.screen_name(token.as_bytes())?;
        text_of(name, "The faction upgrade's name key").map(Some)
    }

    pub fn ability_name_key(&self, from: &dyn Holder, token: &str) -> Result<Option<String>, String> {
        Ok(self.abilities(from)?.name_key(token.as_bytes()).filter(|key| !key.is_empty()).map(str::to_owned))
    }
}

impl Recorded {
    pub(crate) fn new(content: Arc<crate::content::Content>) -> Self {
        Self { content, decoded: RwLock::new(Arc::new(Decoded::default())), catalogues: Mutex::default() }
    }

    fn decoded(&self) -> Arc<Decoded> {
        Arc::clone(&self.decoded.read().unwrap_or_else(PoisonError::into_inner))
    }

    pub(crate) fn focus_icons(&self, token: &str, continuous: bool) -> Result<Arc<content_reader_script::scripted_keys::ScriptedKey>, String> {
        let decoded = self.decoded();
        let focuses = decoded.focuses_in(&*self.content, continuous)?;
        match focuses.get(token).map_err(|gap| format!("focus {token}: {gap}"))?.map(|def| &def.icon) {
            Some(StaticIcon::TriggerDependent(icons)) => Ok(Arc::clone(icons)),
            _ => Err(format!("focus {token} has no scripted icon")),
        }
    }

    fn clear_decoded(&self) {
        *self.decoded.write().unwrap_or_else(PoisonError::into_inner) = Arc::default();
    }

    fn shed_decoded(&self) {
        self.decoded().shed_heavy();
    }
}

const TRAIT_SKILLS: [(&str, usize); 6] = [("attack", 0), ("defense", 1), ("planning", 3), ("logistics", 2), ("maneuvering", 4), ("coordination", 5)];

fn skill_name(component: content_reader_key_names::unit_leader::Component) -> &'static str {
    use content_reader_key_names::unit_leader::Component;
    match component {
        Component::Attack => "attack",
        Component::Defense => "defense",
        Component::Planning => "planning",
        Component::Logistics => "logistics",
        Component::Maneuvering => "maneuvering",
        Component::Coordination => "coordination",
    }
}

fn modifier_block(modifiers: &content_reader_script::modifiers::Modifiers) -> ModifierBlock {
    ModifierBlock {
        values: modifiers.listed().map(|modifier| ModifierAmount { name: modifier.name.clone(), value: modifier.value }).collect(),
        tooltips: modifiers.tooltips(),
    }
}

fn stat_adjuster(adjuster: &content_reader_key_names::unit_leader::Adjuster) -> StatAdjuster {
    StatAdjuster { key: adjuster.key.clone(), attack: adjuster.attack, defence: adjuster.defence, movement: adjuster.movement }
}

pub(crate) const IDEAS: &[&str] = &["common/ideas"];
pub(crate) const IDEA_TAGS: &[&str] = &["common/idea_tags"];
pub(crate) const IDEAS_AND_CHARACTERS: &[&str] = &["common/ideas", "common/characters"];
pub(crate) const CHARACTERS: &[&str] = &["common/characters"];
pub(crate) const DECISIONS: &[&str] = &["common/decisions"];
pub(crate) const FOCUSES: &[&str] = &["common/national_focus"];
pub(crate) const CONTINUOUS_FOCUSES: &[&str] = &["common/continuous_focus"];
pub(crate) const FACTIONS: &[&str] = &["common/factions"];
pub(crate) const LEADERS: &[&str] = &["common/unit_leader"];
pub(crate) const OPERATIONS: &[&str] = &["common/operations"];
pub(crate) const REGIONS: &[&str] = &["map/strategicregions"];
pub(crate) const TERRAIN: &[&str] = &["common/terrain"];
pub(crate) const STATES: &[&str] = &["history/states"];
pub(crate) const WEATHER: &[&str] = &["map/weatherpositions.txt", "map/seasons.txt", "common/weather"];
pub(crate) const BUILDINGS: &[&str] = &["common/buildings"];
pub(crate) const AGENCY: &[&str] = &["common/intelligence_agency_upgrades"];
pub(crate) const DEFINES: &[&str] = &["common/defines"];
pub(crate) const MODIFIERS: &[&str] = &["common/modifiers"];
pub(crate) const SPRITES: &[&str] = &["interface", "gfx"];
pub(crate) const INTERFACE: &[&str] = &["interface"];
pub(crate) const IDEOLOGIES: &[&str] = &["common/ideologies"];
pub(crate) const OCCUPATION: &[&str] = &["common/occupation_laws"];
pub(crate) const BALANCES: &[&str] = &["common/bop"];
pub(crate) const AUTONOMY: &[&str] = &["common/autonomous_states"];
pub(crate) const UNITS: &[&str] = &["common/units"];
pub(crate) const EQUIPMENT: &[&str] = &["common/units/equipment"];
pub(crate) const UNIT_TAGS: &[&str] = &["common/unit_tags"];
pub(crate) const WAR_GOALS: &[&str] = &["common/wargoals"];
pub(crate) const EVENTS: &[&str] = &["events"];
pub(crate) const ON_ACTIONS: &[&str] = &["common/on_actions"];
pub(crate) const DIVISION_NAMES: &[&str] = &["common/units/names_divisions"];
pub(crate) const MEDALS: &[&str] = &["common/unit_medals"];
pub(crate) const TECHNOLOGIES: &[&str] = &["common/technologies", "common/technology_tags", "interface"];
pub(crate) const RESEARCH_FOLDERS: &[&str] = &["common/technology_tags"];
pub(crate) const DOCTRINES: &[&str] = &["common/doctrines"];
pub(crate) const SPECIAL_PROJECTS: &[&str] = &["common/special_projects"];
pub(crate) const ABILITIES: &[&str] = &["common/abilities"];
pub(crate) const PROVINCE_TERRAIN: &[&str] = &["map/definition.csv", "map/default.map", "common/terrain"];

impl Recorded {
    fn catalogue(&self, folders: &'static [&'static str]) -> Result<Option<Arc<content_reader_layers::content::reach::Catalogue>>, String> {
        let layers = Holder::layers(&*self.content)?;
        let reach = layers.unproven_reach();
        if reach.is_empty() {
            return Ok(None);
        }
        let mut held = self.catalogues.lock().unwrap_or_else(PoisonError::into_inner);
        let key = folders.as_ptr() as usize;
        Ok(Some(Arc::clone(held.entry(key).or_insert_with(|| Arc::new(reach.catalogue(folders))))))
    }

    fn withheld_key(&self, folders: &'static [&'static str], key: &str) -> Result<(), String> {
        match self.catalogue(folders) {
            Ok(Some(catalogue)) => catalogue.key(key),
            _ => Ok(()),
        }
    }

    fn withheld_path(&self, path: &str) -> Result<(), String> {
        let Ok(layers) = Holder::layers(&*self.content) else { return Ok(()) };
        match layers.unproven_answer(path.replace('\\', "/").as_bytes()) {
            Some((_, why)) => Err(format!("{path} is withheld: {why}")),
            None => Ok(()),
        }
    }

    fn withheld_whole(&self, folders: &'static [&'static str]) -> Result<(), String> {
        match self.catalogue(folders) {
            Ok(Some(catalogue)) => catalogue.whole(),
            _ => Ok(()),
        }
    }

    fn found<T>(&self, folders: &'static [&'static str], found: Result<Option<T>, String>) -> Result<Option<T>, String> {
        match found {
            Ok(None) => match self.catalogue(folders) {
                Ok(Some(catalogue)) => catalogue.miss().map(|()| None),
                _ => Ok(None),
            },
            found => found,
        }
    }
}

fn refused<T>() -> Result<T, String> {
    Err(NO_DEFINITIONS.to_owned())
}

mod source {
    use dataset::definitions::*;

    use super::{Recorded, refused};

    impl DefinitionSource for Recorded {
        fn recorded_stack(&self) -> Option<std::sync::Arc<dyn std::any::Any + Send + Sync>> {
            self.content.stack().ok().map(|stack| stack as std::sync::Arc<dyn std::any::Any + Send + Sync>)
        }

        fn idea(&self, token: &str) -> Result<Option<Idea>, String> {
            self.withheld_key(super::IDEAS, token)?;
            self.found(super::IDEAS, self.decoded().idea(&*self.content, token))
        }

        fn idea_category(&self, slot: &str) -> Result<Option<String>, String> {
            self.withheld_key(super::IDEA_TAGS, slot)?;
            self.found(super::IDEA_TAGS, self.decoded().idea_category(&*self.content, slot))
        }

        fn decision(&self, token: &str) -> Result<Option<Decision>, String> {
            self.withheld_key(super::DECISIONS, token)?;
            self.found(super::DECISIONS, self.decoded().decision(&*self.content, token))
        }

        fn focus(&self, token: &str) -> Result<Option<Focus>, String> {
            self.withheld_key(super::FOCUSES, token)?;
            self.found(super::FOCUSES, self.decoded().focus(&*self.content, token))
        }

        fn faction_template(&self, template: &str, token_of: &mut TokenOf<'_>) -> Result<Option<String>, String> {
            self.withheld_key(super::FACTIONS, template)?;
            self.found(super::FACTIONS, self.decoded().faction_template(&*self.content, template, token_of))
        }

        fn faction_goal(&self, goal: &str, token_of: &mut TokenOf<'_>) -> Result<Option<Goal>, String> {
            self.withheld_key(super::FACTIONS, goal)?;
            self.found(super::FACTIONS, self.decoded().faction_goal(&*self.content, goal, token_of))
        }

        fn leader_trait(&self, ordinal: u32) -> Result<Option<LeaderTrait>, String> {
            self.withheld_whole(super::LEADERS)?;
            self.decoded().leader_trait(&*self.content, ordinal)
        }

        fn operation(&self, token: &str) -> Result<Option<Operation>, String> {
            self.withheld_key(super::OPERATIONS, token)?;
            self.found(super::OPERATIONS, self.decoded().operation(&*self.content, token))
        }

        fn strategic_region(&self, id: u32) -> Result<Option<StrategicRegion>, String> {
            self.withheld_key(super::REGIONS, &id.to_string())?;
            self.found(super::REGIONS, self.decoded().strategic_region(&*self.content, id))
        }

        fn strategic_region_empty(&self, id: u32) -> Result<bool, String> {
            self.withheld_key(super::REGIONS, &id.to_string())?;
            let empty = self.decoded().strategic_region_empty(&*self.content, id)?;
            if !empty {
                self.found(super::REGIONS, self.decoded().strategic_region(&*self.content, id))?;
            }
            Ok(empty)
        }

        fn terrain(&self, name: &str) -> Result<Option<Terrain>, String> {
            self.withheld_key(super::TERRAIN, name)?;
            self.found(super::TERRAIN, self.decoded().terrain(&*self.content, name))
        }

        fn state(&self, id: u32) -> Result<Option<State>, String> {
            self.withheld_key(super::STATES, &id.to_string())?;
            self.found(super::STATES, self.decoded().state(&*self.content, id))
        }

        fn temperature_content(&self) -> Result<std::sync::Arc<replay_data::temperature::Content>, String> {
            self.withheld_whole(super::WEATHER)?;
            self.decoded().temperature_content(&*self.content)
        }

        fn building(&self, token: &str) -> Result<Option<Building>, String> {
            self.withheld_key(super::BUILDINGS, token)?;
            self.found(super::BUILDINGS, self.decoded().building(&*self.content, token))
        }

        fn buildings(&self) -> Result<Vec<(String, Building)>, String> {
            self.withheld_whole(super::BUILDINGS)?;
            self.decoded().building_types(&*self.content)
        }

        fn factory_buildings(&self) -> Result<Vec<FactoryBuilding>, String> {
            self.withheld_whole(super::BUILDINGS)?;
            self.decoded().factory_buildings(&*self.content)
        }

        fn agency_upgrades(&self) -> Result<Vec<dataset::definitions::AgencyUpgradeBranch>, String> {
            self.withheld_whole(super::AGENCY)?;
            self.decoded().agency_upgrades(&*self.content)
        }

        fn leader_trait_values(&self) -> Result<Vec<LeaderTraitValues>, String> {
            self.withheld_whole(super::LEADERS)?;
            self.decoded().leader_trait_values(&*self.content)
        }

        fn leader_skill_values(&self) -> Result<Vec<LeaderSkillValues>, String> {
            self.withheld_whole(super::LEADERS)?;
            self.decoded().leader_skill_values(&*self.content)
        }

        fn define_fixed5(&self, section: &str, name: &str) -> Result<i64, String> {
            self.withheld_key(super::DEFINES, name)?;
            self.decoded().define_fixed5(&*self.content, section, name)
        }

        fn define_i32(&self, section: &str, name: &str) -> Result<i32, String> {
            self.withheld_key(super::DEFINES, name)?;
            self.decoded().define_i32(&*self.content, section, name)
        }

        fn define_text(&self, section: &str, name: &str) -> Result<String, String> {
            self.withheld_key(super::DEFINES, name)?;
            self.decoded().define_text(&*self.content, section, name)
        }

        fn leader_skill_cost(&self, skill: i32, category: i32) -> Result<Option<i32>, String> {
            self.withheld_whole(super::LEADERS)?;
            self.decoded().leader_skill_cost(&*self.content, skill, category)
        }

        fn sprite(&self, name: &str) -> Result<Option<Sprite>, String> {
            self.withheld_key(super::SPRITES, name)?;
            let sprite = self.found(super::SPRITES, self.decoded().sprite(&*self.content, name))?;
            if let Some(texture) = sprite.as_ref().and_then(|sprite| sprite.texture.as_deref()) {
                self.withheld_path(texture)?;
            }
            Ok(sprite)
        }

        fn sprite_declared(&self, name: &str) -> Result<bool, String> {
            self.decoded().sprite_declared(&*self.content, name)
        }

        fn ideology(&self, token: &str) -> Result<Option<Ideology>, String> {
            self.withheld_key(super::IDEOLOGIES, token)?;
            self.found(super::IDEOLOGIES, self.decoded().ideology(&*self.content, token))
        }

        fn occupation_law(&self, token: &str) -> Result<Option<OccupationLaw>, String> {
            self.withheld_key(super::OCCUPATION, token)?;
            self.found(super::OCCUPATION, self.decoded().occupation_law(&*self.content, token))
        }

        fn power_balance(&self, token: &str) -> Result<Option<PowerBalance>, String> {
            self.withheld_key(super::BALANCES, token)?;
            self.found(super::BALANCES, self.decoded().power_balance(&*self.content, token))
        }

        fn autonomy_tiers(&self) -> Result<std::sync::Arc<[String]>, String> {
            self.withheld_whole(super::AUTONOMY)?;
            self.decoded().autonomy_tiers(&*self.content)
        }

        fn sub_unit(&self, token: &str) -> Result<Option<SubUnit>, String> {
            self.withheld_key(super::UNITS, token)?;
            self.found(super::UNITS, self.decoded().sub_unit(&*self.content, token))
        }

        fn sub_unit_name(&self, index: u32) -> Result<Option<String>, String> {
            self.withheld_whole(super::UNITS)?;
            self.decoded().sub_unit_name(&*self.content, index)
        }

        fn equipment_archetype(&self, token: &str) -> Result<Option<String>, String> {
            self.withheld_key(super::EQUIPMENT, token)?;
            self.found(super::EQUIPMENT, self.decoded().equipment_archetype(&*self.content, token))
        }

        fn equipment_category(&self, token: &str) -> Result<Option<String>, String> {
            self.withheld_key(super::EQUIPMENT, token)?;
            self.found(super::EQUIPMENT, self.decoded().equipment_category(&*self.content, token))
        }

        fn equipment_logistics(&self, archetype: &str) -> Result<EquipmentLogistics, String> {
            self.withheld_key(super::EQUIPMENT, archetype)?;
            let decoded = self.decoded();
            let equipment = decoded.equipment(&*self.content)?;
            let kind = equipment.named(archetype).filter(|kind| kind.is_archetype)
                .ok_or_else(|| format!("The recording's equipment definitions have no archetype named {archetype}"))?;
            Ok(EquipmentLogistics { category: equipment.category(kind), supply_truck: kind.supply_truck })
        }

        fn equipment_archetypes_in_category(&self, category: &str) -> Result<Option<Vec<String>>, String> {
            if self.catalogue(super::EQUIPMENT)?.is_some_and(|catalogue| !catalogue.is_clear()) {
                return Ok(None);
            }
            let decoded = self.decoded();
            let Some(mask) = decoded.unit_category_mask(&*self.content, category)? else {
                return Ok(Some(Vec::new()));
            };
            let equipment = decoded.equipment(&*self.content)?;
            let mut out = Vec::new();
            for kind in &equipment.equipment {
                if kind.is_archetype && equipment.category(kind) & mask != 0
                    && let Ok(name) = kind.name_str()
                {
                    out.push(name.to_owned());
                }
            }
            Ok(Some(out))
        }

        fn equipment_stat(&self, index: u32) -> Result<Option<dataset::definitions::EquipmentStat>, String> {
            self.withheld_whole(super::EQUIPMENT)?;
            self.decoded().equipment_stat(&*self.content, index)
        }

        fn equipment_reworkable(&self, token: &str, target: ReworkTarget) -> Result<Option<bool>, String> {
            self.withheld_key(super::EQUIPMENT, token)?;
            self.found(super::EQUIPMENT, self.decoded().equipment_reworkable(&*self.content, token, target))
        }

        fn equipment_rank(&self, query: &dataset::definitions::EquipmentRankQuery<'_>) -> Result<Option<dataset::definitions::EquipmentRank>, String> {
            self.withheld_whole(super::EQUIPMENT)?;
            self.decoded().equipment_rank(&*self.content, query)
        }

        fn unit_category_mask(&self, name: &str) -> Result<Option<u64>, String> {
            self.withheld_key(super::UNIT_TAGS, name)?;
            self.found(super::UNIT_TAGS, self.decoded().unit_category_mask(&*self.content, name))
        }

        fn air_archetype_order(&self, archetype: &str) -> Result<Option<u32>, String> {
            self.withheld_key(super::EQUIPMENT, archetype)?;
            self.found(super::EQUIPMENT, self.decoded().air_archetype_order(&*self.content, archetype))
        }

        fn equipment_type_icon(&self, archetype: &str, tag: Option<&str>) -> Result<Option<String>, String> {
            self.withheld_key(super::EQUIPMENT, archetype)?;
            self.found(super::EQUIPMENT, self.decoded().equipment_type_icon(&*self.content, archetype, tag))
        }

        fn variant_icon(&self, _query: &VariantIconQuery) -> Result<Option<Picture>, String> {
            refused()
        }

        fn gui_button_tooltip(&self, window: &str, button: &str) -> Result<Option<String>, String> {
            self.withheld_key(super::INTERFACE, window)?;
            self.found(super::INTERFACE, self.decoded().gui_button_tooltip(&*self.content, window, button))
        }

        fn idea_name(&self, query: IdeaNameQuery<'_>) -> Result<Option<IdeaName>, String> {
            self.withheld_key(super::IDEAS_AND_CHARACTERS, query.token)?;
            self.found(super::IDEAS_AND_CHARACTERS, self.decoded().idea_name(&*self.content, query))
        }

        fn leader_trait_name_key(&self, token: &str, tag: &str) -> Result<Option<String>, String> {
            self.withheld_key(super::LEADERS, token)?;
            self.found(super::LEADERS, self.decoded().leader_trait_name_key(&*self.content, token, tag))
        }

        fn decision_name_key(&self, token: &str, tag: &str, cosmetic: &str, ruling_group: &str) -> Result<Option<String>, String> {
            self.withheld_key(super::DECISIONS, token)?;
            self.found(super::DECISIONS, self.decoded().decision_name_key(&*self.content, token, tag, cosmetic, ruling_group))
        }

        fn faction_goal_icon(&self, goal: &str) -> Result<Option<String>, String> {
            self.withheld_key(super::FACTIONS, goal)?;
            self.found(super::FACTIONS, self.decoded().faction_goal_icon(&*self.content, goal))
        }

        fn gui_icon_sprite(&self, window: &str, icon: &str) -> Result<Option<String>, String> {
            self.withheld_key(super::INTERFACE, window)?;
            self.found(super::INTERFACE, self.decoded().gui_icon_sprite(&*self.content, window, icon))
        }

        fn gui_icon_frame(&self, window: &str, containers: &[&str], icon: &str) -> Result<(String, u32), String> {
            self.withheld_key(super::INTERFACE, window)?;
            let guis = self.decoded().gui_window(&*self.content, window)?;
            let (sprite, frame) = content_reader_gui::gui::native::window_icon_frame(&guis, window, containers, icon, &mut Vec::new()).map_err(|error| error.to_string())?;
            let frame = u32::try_from(frame).map_err(|_| format!("{window}.{icon} depends on the control state"))?;
            Ok((sprite, frame.saturating_sub(1)))
        }

        fn leader_trait_required(&self, token: &str) -> Result<Option<i32>, String> {
            self.withheld_key(super::LEADERS, token)?;
            self.found(super::LEADERS, self.decoded().leader_trait_required(&*self.content, token))
        }

        fn country_name_with(&self, chain: &[NamingLook], suffix: &str) -> Result<String, String> {
            self.decoded().country_name_with(&*self.content, chain, suffix)
        }

        fn war_goal_name_prefix(&self, goal_type: &str) -> Result<String, String> {
            self.withheld_key(super::WAR_GOALS, goal_type)?;
            self.decoded().war_goal_name_prefix(&*self.content, goal_type)
        }

        fn event(&self, token: &str) -> Result<Option<Event>, String> {
            self.withheld_key(super::EVENTS, token)?;
            self.found(super::EVENTS, self.decoded().event(&*self.content, token))
        }

        fn event_hidden(&self, token: &str) -> Result<bool, String> {
            self.withheld_key(super::EVENTS, token)?;
            self.decoded().event_hidden(&*self.content, token)
        }

        fn ace_event(&self, token: &str) -> Result<bool, String> {
            self.withheld_key(super::ON_ACTIONS, token)?;
            let ace = self.decoded().ace_event(&*self.content, token)?;
            if !ace {
                self.found::<()>(super::ON_ACTIONS, Ok(None))?;
            }
            Ok(ace)
        }

        fn decision_icon(&self, token: &str) -> Result<Option<String>, String> {
            self.withheld_key(super::DECISIONS, token)?;
            self.found(super::DECISIONS, self.decoded().decision_icon(&*self.content, token))
        }

        fn division_name_group(&self, group: &[u8], order: i32, ordered: bool) -> Result<String, String> {
            self.withheld_key(super::DIVISION_NAMES, &String::from_utf8_lossy(group))?;
            self.decoded().division_name_group(&*self.content, group, order, ordered)
        }

        fn medal(&self, ordinal: i32, token: &str) -> Result<Option<Medal>, String> {
            self.withheld_key(super::MEDALS, token)?;
            self.found(super::MEDALS, self.decoded().medal(&*self.content, ordinal, token))
        }

        fn static_modifier(&self, name: &str, effect: &str) -> Result<i64, String> {
            self.withheld_key(super::MODIFIERS, name)?;
            self.decoded().static_modifier(&*self.content, name, effect)
        }

        fn define_numbers(&self, section: &str, name: &str) -> Result<Vec<f64>, String> {
            self.withheld_key(super::DEFINES, name)?;
            self.decoded().define_numbers(&*self.content, section, name)
        }

        fn define_fixed5_array(&self, section: &str, name: &str) -> Result<Vec<i64>, String> {
            self.withheld_key(super::DEFINES, name)?;
            self.decoded().define_fixed5_array(&*self.content, section, name)
        }

        fn focus_details(&self, token: &str, continuous: bool, tag: Option<&str>) -> Result<Option<FocusDetails>, String> {
            self.withheld_key(if continuous { super::CONTINUOUS_FOCUSES } else { super::FOCUSES }, token)?;
            self.found(if continuous { super::CONTINUOUS_FOCUSES } else { super::FOCUSES }, self.decoded().focus_details(&*self.content, token, continuous, tag))
        }

        fn idea_categories(&self) -> Result<IdeaCategories, String> {
            self.withheld_whole(super::IDEA_TAGS)?;
            self.decoded().idea_categories(&*self.content)
        }

        fn idea_category_info(&self, name: &str) -> Result<Option<IdeaCategory>, String> {
            self.withheld_key(super::IDEA_TAGS, name)?;
            self.found(super::IDEA_TAGS, self.decoded().idea_category_info(&*self.content, name))
        }

        fn idea_icon(&self, token: &str, character: Option<&str>, tag: Option<&str>) -> Result<Option<IconAsset>, String> {
            self.withheld_key(super::IDEAS, token)?;
            self.found(super::IDEAS, self.decoded().idea_icon(&*self.content, token, character, tag))
        }

        fn idea_description_key(&self, token: &str) -> Result<Option<String>, String> {
            self.withheld_key(super::IDEAS, token)?;
            self.found(super::IDEAS, self.decoded().idea_description_key(&*self.content, token))
        }

        fn character_info(&self, script_token: &str) -> Result<Option<CharacterInfo>, String> {
            self.withheld_key(super::CHARACTERS, script_token)?;
            self.found(super::CHARACTERS, self.decoded().character_info(&*self.content, script_token))
        }

        fn advisor_character(&self, idea_token: &str) -> Result<Option<AdvisorRole>, String> {
            self.withheld_key(super::IDEAS_AND_CHARACTERS, idea_token)?;
            self.found(super::IDEAS_AND_CHARACTERS, self.decoded().advisor_character(&*self.content, idea_token))
        }

        fn province_strategic_region(&self, province: u32) -> Result<Option<u32>, String> {
            self.withheld_whole(super::REGIONS)?;
            self.decoded().province_strategic_region(&*self.content, province)
        }

        fn province_state(&self, province: u32) -> Result<Option<u32>, String> {
            self.withheld_whole(super::STATES)?;
            self.decoded().province_state(&*self.content, province)
        }

        fn research_folders(&self) -> Result<Vec<ResearchFolder>, String> {
            self.withheld_whole(super::RESEARCH_FOLDERS)?;
            self.decoded().research_folders(&*self.content)
        }

        fn technology_details(&self, token: &str, database_index: Option<u32>) -> Result<Option<TechnologyDetails>, String> {
            self.withheld_key(super::TECHNOLOGIES, token)?;
            self.found(super::TECHNOLOGIES, self.decoded().technology_details(&*self.content, token, database_index))
        }

        fn doctrine_folders(&self) -> Result<Vec<String>, String> {
            self.withheld_whole(super::DOCTRINES)?;
            self.decoded().doctrine_folders(&*self.content)
        }

        fn doctrine_folder(&self, token: &str) -> Result<Option<DoctrineFolderInfo>, String> {
            self.withheld_key(super::DOCTRINES, token)?;
            self.found(super::DOCTRINES, self.decoded().doctrine_folder(&*self.content, token))
        }

        fn doctrine_grand(&self, token: &str) -> Result<Option<DoctrineChoice>, String> {
            self.withheld_key(super::DOCTRINES, token)?;
            self.found(super::DOCTRINES, self.decoded().doctrine_grand(&*self.content, token))
        }

        fn doctrine_track_name_key(&self, grand_token: &str, track_ordinal: usize) -> Result<Option<String>, String> {
            self.withheld_key(super::DOCTRINES, grand_token)?;
            self.found(super::DOCTRINES, self.decoded().doctrine_track_name_key(&*self.content, grand_token, track_ordinal))
        }

        fn doctrine_sub(&self, token: &str) -> Result<Option<DoctrineSubInfo>, String> {
            self.withheld_key(super::DOCTRINES, token)?;
            self.found(super::DOCTRINES, self.decoded().doctrine_sub(&*self.content, token))
        }

        fn special_project(&self, token: &str, tag: Option<&str>) -> Result<Option<SpecialProjectInfo>, String> {
            self.withheld_key(super::SPECIAL_PROJECTS, token)?;
            self.found(super::SPECIAL_PROJECTS, self.decoded().special_project(&*self.content, token, tag))
        }

        fn faction_goal_details(&self, goal: &str, token_of: &mut TokenOf<'_>) -> Result<Option<FactionGoalDetails>, String> {
            self.withheld_key(super::FACTIONS, goal)?;
            self.found(super::FACTIONS, self.decoded().faction_goal_details(&*self.content, goal, token_of))
        }

        fn faction_upgrade_name_key(&self, token: &str) -> Result<Option<String>, String> {
            self.withheld_key(super::FACTIONS, token)?;
            self.found(super::FACTIONS, self.decoded().faction_upgrade_name_key(&*self.content, token))
        }

        fn ability_name_key(&self, token: &str) -> Result<Option<String>, String> {
            self.withheld_key(super::ABILITIES, token)?;
            self.found(super::ABILITIES, self.decoded().ability_name_key(&*self.content, token))
        }

        fn faction_upgrade_group_name_key(&self, token: &str) -> Result<Option<String>, String> {
            self.withheld_key(super::FACTIONS, token)?;
            self.found(super::FACTIONS, self.decoded().faction_upgrade_group_name_key(&*self.content, token))
        }

        fn province_terrain(&self, province: u32) -> Result<Option<String>, String> {
            self.withheld_whole(super::PROVINCE_TERRAIN)?;
            self.decoded().province_terrain(&*self.content, province)
        }

        fn shed_caches(&self, evict_idle: bool) {
            self.shed_decoded();
            if evict_idle {
                self.content.shed_caches();
            } else {
                self.content.shed_heavy_caches();
            }
        }

        fn hold_caches(&self) {
            self.content.hold_caches();
        }

        fn has_caches(&self) -> bool {
            self.content.has_caches() || self.decoded().any_loaded()
        }

        fn has_sheddable_caches(&self) -> bool {
            self.content.has_sheddable_caches() || self.decoded().has_sheddable()
        }

        fn release_caches(&self) {
            self.clear_decoded();
            self.content.release_caches();
        }

        fn lacking(&self) -> Option<[u8; 32]> {
            self.content.lacking()
        }

        fn is_unsound(&self) -> bool {
            self.content.is_unsound()
        }

        fn hold(&self) {
            self.content.hold();
        }

        fn watch(&self) {
            self.content.watch();
        }

        fn is_as_read(&self) -> bool {
            self.content.is_as_read()
        }

        fn digest(&self, hash: &mut Hasher) {
            let language = self.content.language();
            hash.update(b"recording-facts/definitions/v3");
            hash.update(&(language.len() as u64).to_le_bytes());
            hash.update(language.as_bytes());
            self.content.digest(hash);
        }
    }
}

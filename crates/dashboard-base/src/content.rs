
use crate::{Source, invalid, products::ContentOptions};
use content_reader_localisation::localisation::{self, Localisation};
use replay_data::identity::Verification;
use std::{io, path::PathBuf, sync::Arc};

pub type ContentKey = (PathBuf, PathBuf, bool);

pub fn content_key(content: Option<&ContentOptions>) -> Option<ContentKey> {
    content.map(|content| {
        (
            content.options.game_dir.clone(),
            content.options.user_dir.clone(),
            content.allow_unverified,
        )
    })
}

pub type LocalisationKey = (ContentKey, PathBuf);

pub fn localisation_key(content: &ContentOptions) -> LocalisationKey {
    (
        content_key(Some(content)).expect("content options given"),
        content.options.cache_dir.clone(),
    )
}

pub fn localisation(source: &Source, content: &ContentOptions) -> io::Result<Arc<Localisation>> {
    localisation_in(source, &content.options, content.allow_unverified, || {
        source.content(&content.options)
    })
}

pub fn localisation_for(
    source: &Source,
    options: &content_reader_layers::ResolveOptions,
    allow_unverified: bool,
    resolved: &Arc<content_reader_layers::content::ResolvedContent>,
) -> io::Result<Arc<Localisation>> {
    localisation_in(source, options, allow_unverified, || Ok(Arc::clone(resolved)))
}

fn localisation_in(
    source: &Source,
    options: &content_reader_layers::ResolveOptions,
    allow_unverified: bool,
    resolved: impl FnOnce() -> io::Result<Arc<content_reader_layers::content::ResolvedContent>>,
) -> io::Result<Arc<Localisation>> {
    let mut warnings = Vec::new();
    check_replay(&source.replay(), allow_unverified, &mut warnings)?;
    let resolved = resolved()?;
    let language = recorded_language(source.replay_ref());
    localisation::read_shared(&resolved.layers, &language, |layers, language| {
        let (localisation, diagnostics) = crate::catalogue::kept::kept(
            crate::catalogue::kept::place::<Localisation>(source, &options.cache_dir, &[]),
            || content_reader_layers::content::diagnostics::capture(|| {
                localisation::read_cached(layers, language, &options.cache_dir)
            }),
        );
        diagnostics.credit();
        localisation
    })
}

pub fn warm(source: &Source, content: &ContentOptions) {
    let _warm = content_reader_layers::content::Generation::inherit();
    let resolved = source.content(&content.options).ok();
    let _generation = resolved.as_ref().map(|content| content.layers.enter_generation());
    let _ = localisation(source, content);
    let _ = crate::catalogue::catalogue(source, content);
}

pub fn warm_checked(source: &Source, content: &ContentOptions) -> io::Result<()> {
    let _warm = content_reader_layers::content::Generation::inherit();
    let resolved = source.content(&content.options)?;
    let _generation = resolved.layers.enter_generation();
    localisation(source, content)?;
    crate::catalogue::catalogue(source, content)?;
    Ok(())
}

pub fn name_localisation(
    source: &Source,
    content: Option<&ContentOptions>,
) -> Result<Arc<Localisation>, String> {
    match content {
        None => Err("Country names show tags until the game folders are chosen.".to_owned()),
        Some(content) => localisation(source, content)
            .map_err(|error| format!("Country names show tags: {error}")),
    }
}

struct RecordedNames(Arc<Localisation>);

impl dataset::NameSource for RecordedNames {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        if self.0.get(key).is_none() {
            return Ok(None);
        }
        crate::catalogue::localised(&self.0, key, crate::catalogue::View::Scripted).map(Some)
    }

    fn format(&self, key: &str, args: &[(&str, dataset::Arg<'_>)]) -> Result<Option<String>, String> {
        if self.0.get(key).is_none() {
            return Ok(None);
        }
        let args: Vec<(&str, localisation::Argument<'_>)> = args
            .iter()
            .map(|&(name, arg)| {
                let arg = match arg {
                    dataset::Arg::Text(text) => localisation::Argument::Text(text),
                    dataset::Arg::Int(value) => localisation::Argument::Int32(value),
                    dataset::Arg::Fixed5(value) => localisation::Argument::Fixed5(value),
                };
                (name, arg)
            })
            .collect();
        crate::catalogue::localised_with(&self.0, key, &args, crate::catalogue::View::Scripted).map(Some)
    }

    fn elided(&self, key: &str, args: &[(&str, dataset::Arg<'_>)]) -> Option<String> {
        let args: Vec<(&str, localisation::Argument<'_>)> = args
            .iter()
            .map(|&(name, arg)| {
                let arg = match arg {
                    dataset::Arg::Text(text) => localisation::Argument::Text(text),
                    dataset::Arg::Int(value) => localisation::Argument::Int32(value),
                    dataset::Arg::Fixed5(value) => localisation::Argument::Fixed5(value),
                };
                (name, arg)
            })
            .collect();
        let text = crate::catalogue::localised_with(&self.0, key, &args, crate::catalogue::View::Plain).ok()?;
        crate::catalogue::elide_scripted(&text)
    }

    fn digest(&self, hash: &mut blake3::Hasher) {
        hash.update(&(self.0.len() as u64).to_le_bytes());
        for (key, value) in self.0.iter() {
            hash.update(&(key.len() as u64).to_le_bytes());
            hash.update(key.as_bytes());
            hash.update(&(value.len() as u64).to_le_bytes());
            hash.update(value.as_bytes());
        }
    }
}

pub fn names(source: &Source, content: Option<&ContentOptions>) -> dataset::Names {
    let Some(content) = content else {
        return dataset::Names::unavailable("The recording's content localisation was not opened for this bake");
    };
    match localisation(source, content) {
        Ok(localisation) => dataset::Names::with_source(Arc::new(RecordedNames(localisation))),
        Err(error) => dataset::Names::unavailable(format!("Content names are unavailable from the recording's own facts: {error}")),
    }
}

type Loaded<T> = std::sync::OnceLock<Result<T, String>>;

struct RecordedDefinitions {
    source: Arc<Source>,
    options: ContentOptions,
    content: Loaded<Arc<content_reader_layers::content::ResolvedContent>>,
    localisation: Loaded<Arc<Localisation>>,
    politics: Loaded<Arc<crate::products::politics_content::PoliticsContent>>,
    decisions: Loaded<Arc<content_reader_politics::decisions::Database>>,
    focuses: Loaded<content_reader_focus::focus::Focuses>,
    leaders: Loaded<content_reader_key_names::unit_leader::Leaders<String>>,
    operations: Loaded<content_reader_military::intelligence::Intelligence>,
    templates: Loaded<Arc<content_reader_politics::faction_templates::Catalog>>,
    goals: Loaded<Arc<content_reader_politics::faction_goals::Catalog>>,
    regions: Loaded<Arc<content_reader_regions::regions::StrategicRegions>>,
    provinces: Loaded<std::collections::BTreeMap<u32, content_reader_map::map::ProvinceDefinition>>,
    terrain: Loaded<content_reader_key_names::terrain::TerrainDefinitions>,
    defines: Loaded<content_reader_defines::defines::Defines>,
    states: Loaded<content_reader_states::states::States>,
    buildings: Loaded<content_reader_key_names::buildings::Buildings>,
    sprites: Loaded<content_reader_gfx::gfx::SpriteSet>,
    ideologies: Loaded<content_reader_key_names::ideologies::Ideologies>,
    power_balances: Loaded<content_reader_politics::power_balance::Database>,
    equipment: Loaded<Arc<content_reader_key_names::equipment::Database>>,
    sub_units: Loaded<content_reader_script::sub_units::SubUnits>,
    sub_unit_needs: Loaded<content_reader_key_names::unit_leader::needs::SubUnitNeeds>,
    air_orders: Loaded<std::collections::BTreeMap<String, u32>>,
    naval_orders: Loaded<std::collections::BTreeMap<String, u32>>,
    guis: Loaded<Arc<content_reader_gui::gui::native::Guis>>,
    catalogue: Loaded<Arc<crate::catalogue::Catalogue>>,
    division_names: Loaded<dashboard_text::unit_names::DivisionNameGroups>,
    medals: Loaded<content_reader_military::unit_medals::Medals>,
    continuous_focuses: Loaded<content_reader_focus::focus::Focuses>,
    province_regions: Loaded<std::collections::BTreeMap<u32, Result<u32, String>>>,
    province_states: Loaded<std::collections::BTreeMap<u32, Result<u32, String>>>,
    technologies: Loaded<TechnologyIndex>,
    doctrines: Loaded<content_reader_military::doctrines::Database>,
    special_projects: Loaded<content_reader_military::special_projects::Catalog>,
    faction_upgrades: Loaded<Arc<content_reader_politics::faction_upgrades::Catalog>>,
    province_terrains: Loaded<std::collections::BTreeMap<u32, Result<String, String>>>,
    icons: Loaded<Arc<crate::products::equipment_icon::IconContent>>,
    variant_icons: std::sync::Mutex<std::collections::HashMap<dataset::definitions::VariantIconQuery, Result<Option<dataset::definitions::Picture>, String>>>,
}

struct TechnologyEntry {
    database_index: Option<u32>,
    presentation: Result<content_reader_military::technology::PresentationName, String>,
    folders: Vec<String>,
}

struct TechnologyIndex {
    entries: std::collections::BTreeMap<String, Vec<TechnologyEntry>>,
    unread: std::collections::BTreeMap<String, String>,
    stopped: Option<String>,
    unplaced: Option<String>,
    folders: Vec<dataset::definitions::ResearchFolder>,
}

impl TechnologyIndex {
    fn get(&self, token: &str) -> Option<&Vec<TechnologyEntry>> {
        self.entries.get(&token.to_ascii_lowercase())
    }

    fn unread(&self, token: &str) -> Option<&str> {
        self.unread
            .get(&token.to_ascii_lowercase())
            .or(self.stopped.as_ref())
            .map(String::as_str)
    }

    fn lookup(&self, token: &str, at: Option<u32>) -> Result<Option<&TechnologyEntry>, String> {
        let definitions = self.get(token).map_or(&[][..], Vec::as_slice);
        if let Some(at) = at {
            if let Some(def) = definitions.iter().find(|def| def.database_index == Some(at)) {
                return Ok(Some(def));
            }
            return match &self.unplaced {
                Some(why) => Err(format!(
                    "technology {token}: recorded template {at} is no definition of known place, and {why}, so which definition it is is unknown"
                )),
                None if definitions.is_empty() => Ok(None),
                None => Err(format!(
                    "technology {token}: recorded template {at} is none of its {} definitions",
                    definitions.len()
                )),
            };
        }
        if let Some(why) = self.unread(token) {
            return Err(format!(
                "technology {token} may be defined in a file not read whole ({why}), and which definition it is was not recorded"
            ));
        }
        let Some(first) = definitions.first() else {
            return Ok(None);
        };
        if definitions[1..]
            .iter()
            .all(|other| other.presentation == first.presentation && other.folders == first.folders)
        {
            return Ok(Some(first));
        }
        Err(format!(
            "technology {token} is defined {} times with different names or folders, and which definition it is was not recorded",
            definitions.len()
        ))
    }

    fn resolve_folder(&self, token: &str, folders: &[String]) -> Result<Option<String>, String> {
        let mut undefined: Option<&str> = None;
        for key in folders {
            match self.folders.iter().find(|f| f.key == *key) {
                Some(def) if def.available == Some(true) => return Ok(Some(def.key.clone())),
                Some(def) if def.available == Some(false) => {}
                Some(_) => {
                    return Err(format!(
                        "technology {token} is placed in research folder {key} whose availability cannot be decided from content before any available folder"
                    ));
                }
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
}

fn loaded<T>(held: &Loaded<T>, load: impl FnOnce() -> Result<T, String>) -> Result<&T, String> {
    held.get_or_init(load).as_ref().map_err(Clone::clone)
}

fn building_of(building: &content_reader_key_names::buildings::BuildingType) -> dataset::definitions::Building {
    dataset::definitions::Building {
        name_key: building.name.clone(),
        icon_frame: u32::try_from(building.icon_frame).ok().and_then(|frame| frame.checked_sub(1)),
        special_icon: (!building.special_icon.is_empty()).then(|| building.special_icon.clone()),
    }
}

impl RecordedDefinitions {
    fn new(source: Arc<Source>, options: ContentOptions) -> Self {
        Self {
            source,
            options,
            content: Default::default(),
            localisation: Default::default(),
            politics: Default::default(),
            decisions: Default::default(),
            focuses: Default::default(),
            leaders: Default::default(),
            operations: Default::default(),
            templates: Default::default(),
            goals: Default::default(),
            regions: Default::default(),
            provinces: Default::default(),
            terrain: Default::default(),
            defines: Default::default(),
            states: Default::default(),
            buildings: Default::default(),
            sprites: Default::default(),
            ideologies: Default::default(),
            power_balances: Default::default(),
            equipment: Default::default(),
            sub_units: Default::default(),
            sub_unit_needs: Default::default(),
            air_orders: Default::default(),
            naval_orders: Default::default(),
            guis: Default::default(),
            catalogue: Default::default(),
            division_names: Default::default(),
            medals: Default::default(),
            province_regions: Default::default(),
            province_states: Default::default(),
            continuous_focuses: Default::default(),
            technologies: Default::default(),
            doctrines: Default::default(),
            special_projects: Default::default(),
            faction_upgrades: Default::default(),
            province_terrains: Default::default(),
            icons: Default::default(),
            variant_icons: Default::default(),
        }
    }

    fn content(&self) -> Result<&Arc<content_reader_layers::content::ResolvedContent>, String> {
        loaded(&self.content, || {
            self.source
                .in_scope(|| {
                    let mut warnings = Vec::new();
                    check_replay(&self.source.replay(), self.options.allow_unverified, &mut warnings)?;
                    self.source.content(&self.options.options)
                })
                .map_err(|error| format!("The recording's content stack is unreadable: {error}"))
        })
    }

    fn localisation(&self) -> Result<&Localisation, String> {
        loaded(&self.localisation, || {
            let resolved = self.content()?;
            self.source
                .in_scope(|| localisation_for(&self.source, &self.options.options, self.options.allow_unverified, resolved))
                .map_err(|error| format!("The recording's localisation is unreadable: {error}"))
        })
        .map(|localisation| &**localisation)
    }

    fn politics(&self) -> Result<&crate::products::politics_content::PoliticsContent, String> {
        loaded(&self.politics, || {
            self.source
                .in_scope(|| crate::products::politics_content::politics_content(&self.source, &self.options))
                .map_err(|error| format!("The recording's politics content is unreadable: {error}"))
        })
        .map(|politics| &**politics)
    }

    fn layers(&self) -> Result<&content_reader_layers::ResolvedLayers, String> {
        Ok(&self.content()?.layers)
    }

    fn leaders(&self) -> Result<&content_reader_key_names::unit_leader::Leaders<String>, String> {
        loaded(&self.leaders, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| content_reader_key_names::unit_leader::Leaders::<String>::load(layers, &|_| None))
                .map_err(|error| format!("The recording's leader definitions are unreadable: {error}"))
        })
    }

    fn provinces(&self) -> Result<&std::collections::BTreeMap<u32, content_reader_map::map::ProvinceDefinition>, String> {
        loaded(&self.provinces, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| {
                    let files = content_reader_key_names::terrain::read_default_map(layers)?;
                    let definitions = content_reader_map::map::read_definitions(&layers.read(&files.file("definitions")?)?)?;
                    Ok::<_, io::Error>(definitions.provinces)
                })
                .map_err(|error| format!("The recording's province definitions are unreadable: {error}"))
        })
    }

    fn defines(&self) -> Result<&content_reader_defines::defines::Defines, String> {
        loaded(&self.defines, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| crate::catalogue::defines_for_layers(layers))
                .map_err(|error| format!("The recording's defines are unreadable: {error}"))
        })
    }

    fn buildings(&self) -> Result<&content_reader_key_names::buildings::Buildings, String> {
        loaded(&self.buildings, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| content_reader_key_names::buildings::read(layers))
                .map_err(|error| format!("The recording's building definitions are unreadable: {error}"))
        })
    }

    fn decisions(&self) -> Result<&Arc<content_reader_politics::decisions::Database>, String> {
        loaded(&self.decisions, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| content_reader_politics::decisions::read_shared(layers))
                .map_err(|error| format!("The recording's decisions are unreadable: {error}"))
        })
    }

    fn goals(&self) -> Result<&Arc<content_reader_politics::faction_goals::Catalog>, String> {
        loaded(&self.goals, || content_reader_politics::faction_goals::cached(self.layers()?))
    }

    fn sprites(&self) -> Result<&content_reader_gfx::gfx::SpriteSet, String> {
        loaded(&self.sprites, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| content_reader_gfx::gfx::read(layers))
                .map_err(|error| format!("The recording's sprite catalogue is unreadable: {error}"))
        })
    }

    fn equipment(&self) -> Result<&Arc<content_reader_key_names::equipment::Database>, String> {
        loaded(&self.equipment, || {
            let layers = self.layers()?;
            let db = self
                .source
                .in_scope(|| content_reader_key_names::equipment::Database::shared_complete(layers))
                .map_err(|error| format!("The recording's equipment definitions are unreadable: {error}"))?;
            if let Some(why) = &db.lost {
                return Err(format!("The recording's equipment definitions are refused: {why}"));
            }
            Ok(db)
        })
    }

    fn sub_units(&self) -> Result<&content_reader_script::sub_units::SubUnits, String> {
        loaded(&self.sub_units, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| content_reader_key_names::unit_leader::sub_units(layers))
                .map_err(|error| format!("The recording's sub-unit definitions are unreadable: {error}"))
        })
    }

    fn sub_unit_needs(&self) -> Result<&content_reader_key_names::unit_leader::needs::SubUnitNeeds, String> {
        loaded(&self.sub_unit_needs, || {
            let layers = self.layers()?;
            let equipment = self.equipment()?;
            self.source
                .in_scope(|| content_reader_key_names::unit_leader::needs::SubUnitNeeds::read(layers, equipment))
                .map_err(|error| format!("The recording's sub-unit equipment needs are unreadable: {error}"))
        })
    }

    fn air_orders(&self) -> Result<&std::collections::BTreeMap<String, u32>, String> {
        use content_reader_key_names::unit_leader::AirWings as _;
        loaded(&self.air_orders, || {
            let units = self.sub_units()?;
            if let Some(gap) = units.gap() {
                return Err(format!("The recording's sub-unit content order is uncertain: {gap}"));
            }
            let equipment = self.equipment()?;
            let mut orders = std::collections::BTreeMap::new();
            let mut next = 0u32;
            for unit in units.in_content_order() {
                if !units.air_wing_sizes(unit, equipment).is_ok_and(|sizes| sizes.iter().any(|&size| size != 0)) {
                    continue;
                }
                let Some(required) = units.air_wing(unit).ok().and_then(|wing| wing.first_requirement.as_ref()) else {
                    continue;
                };
                let Some(at) = equipment.get(required) else {
                    continue;
                };
                let archetype = if equipment.equipment[at].is_archetype {
                    at
                } else {
                    let Some(arch) = equipment.equipment[at].archetype else { continue };
                    arch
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
        })
    }

    fn naval_orders(&self) -> Result<&std::collections::BTreeMap<String, u32>, String> {
        loaded(&self.naval_orders, || {
            let units = self.sub_units()?;
            if let Some(gap) = units.gap() {
                return Err(format!("The recording's sub-unit content order is uncertain: {gap}"));
            }
            let mut orders = std::collections::BTreeMap::new();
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

    fn guis(&self) -> Result<&Arc<content_reader_gui::gui::native::Guis>, String> {
        loaded(&self.guis, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| content_reader_gui::gui::native::read_shared_layers(layers, None))
                .map_err(|error| format!("The recording's interface definitions are unreadable: {error}"))
        })
    }

    fn icons(&self) -> Result<&Arc<crate::products::equipment_icon::IconContent>, String> {
        loaded(&self.icons, || {
            let catalogue = Arc::clone(self.catalogue()?);
            let equipment = Arc::clone(self.equipment()?);
            self.source
                .in_scope(|| crate::products::equipment_icon::IconContent::with_equipment(catalogue, Some(equipment)))
                .map(Arc::new)
                .map_err(|error| format!("The recording's equipment graphics are unreadable: {error}"))
        })
    }

    fn catalogue(&self) -> Result<&Arc<crate::catalogue::Catalogue>, String> {
        loaded(&self.catalogue, || {
            self.source
                .in_scope(|| crate::catalogue::catalogue(&self.source, &self.options))
                .map_err(|error| format!("The recording's content catalogue is unreadable: {error}"))
        })
    }

    fn bound(&self, bound: &content_reader_script::localization_binding::BoundLocalization, token_of: &mut dataset::definitions::TokenOf<'_>) -> Result<String, String> {
        if bound.is_empty() {
            return Ok(String::new());
        }
        let localisation = self.localisation()?;
        let text = dashboard_text::faction_names::bound_name(bound, localisation, |name| token_of(name))?;
        if let Some(open) = text.find('[') {
            let end = text[open..].find(']').map_or(text.len(), |at| open + at + 1);
            return Err(format!(
                "the name holds the scripted expression {:?}, which the game evaluates for the faction and the country viewing it at the hour",
                &text[open..end]
            ));
        }
        crate::catalogue::plain_text(&text)
    }

    fn division_names(&self) -> Result<&dashboard_text::unit_names::DivisionNameGroups, String> {
        loaded(&self.division_names, || {
            let layers = self.layers()?;
            self.source.in_scope(|| dashboard_text::unit_names::DivisionNameGroups::load(layers))
        })
    }

    fn medals(&self) -> Result<&content_reader_military::unit_medals::Medals, String> {
        loaded(&self.medals, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| content_reader_military::unit_medals::Medals::load(layers, &|_| Some(true)))
                .map_err(|error| format!("The recording's medal definitions are unreadable: {error}"))
        })
    }

    fn focuses_in(&self, continuous: bool) -> Result<&content_reader_focus::focus::Focuses, String> {
        if continuous {
            loaded(&self.continuous_focuses, || {
                let layers = self.layers()?;
                self.source
                    .in_scope(|| content_reader_focus::focus::read_database(layers, content_reader_focus::focus::Database::Continuous))
                    .map(|(focuses, _)| focuses)
                    .map_err(|error| format!("The recording's continuous focuses are unreadable: {error}"))
            })
        } else {
            loaded(&self.focuses, || {
                let layers = self.layers()?;
                self.source
                    .in_scope(|| content_reader_focus::focus::read_national(layers))
                    .map(|(focuses, _)| focuses)
                    .map_err(|error| format!("The recording's national focuses are unreadable: {error}"))
            })
        }
    }

    fn province_regions(&self) -> Result<&std::collections::BTreeMap<u32, Result<u32, String>>, String> {
        loaded(&self.province_regions, || {
            let regions = loaded(&self.regions, || {
                let layers = self.layers()?;
                self.source
                    .in_scope(|| strategic_regions(layers))
                    .map_err(|error| format!("The recording's strategic regions are unreadable: {error}"))
            })?;
            let mut by_province = std::collections::BTreeMap::new();
            for (&id, region) in &regions.regions {
                for province in region.native_provinces(|_| true) {
                    if by_province.insert(province, Ok(id)).is_some() {
                        by_province.insert(province, Err(format!("Province {province} belongs to multiple content strategic regions")));
                    }
                }
            }
            Ok(by_province)
        })
    }

    fn province_states(&self) -> Result<&std::collections::BTreeMap<u32, Result<u32, String>>, String> {
        loaded(&self.province_states, || {
            let states = loaded(&self.states, || {
                let layers = self.layers()?;
                let defines = self.defines()?;
                let provinces = self.provinces()?;
                self.source
                    .in_scope(|| content_reader_states::states::read(layers, defines, provinces))
                    .map(|(states, _)| states)
                    .map_err(|error| format!("The recording's state definitions are unreadable: {error}"))
            })?;
            let mut by_province = std::collections::BTreeMap::new();
            for (&id, state) in states.definitions() {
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
        })
    }

    fn province_terrains(&self) -> Result<&std::collections::BTreeMap<u32, Result<String, String>>, String> {
        loaded(&self.province_terrains, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| {
                    let (definitions, map) = content_reader_key_names::terrain::read(layers)?;
                    let provinces = content_reader_map::map::province_terrains(&layers.read(&map.file("definitions")?)?)?;
                    let categories: Vec<Vec<u8>> = definitions.categories.into_iter().map(|category| category.name).collect();
                    let mut by_province = std::collections::BTreeMap::new();
                    for (province, raw) in provinces {
                        let entry = match categories.iter().find(|category| category.eq_ignore_ascii_case(&raw)) {
                            Some(category) => Ok(String::from_utf8_lossy(category).into_owned()),
                            None => Err(format!("province {province}: content terrain category {} is absent", String::from_utf8_lossy(&raw))),
                        };
                        by_province.insert(province, entry);
                    }
                    Ok::<_, io::Error>(by_province)
                })
                .map_err(|error| format!("Land terrain unavailable: {error}"))
        })
    }

    fn technologies(&self) -> Result<&TechnologyIndex, String> {
        loaded(&self.technologies, || {
            let layers = self.layers()?;
            let db = self
                .source
                .in_scope(|| content_reader_military::technology::Database::read(layers))
                .map_err(|error| format!("The recording's technology definitions are unreadable: {error}"))?;
            let folder_defs = self
                .source
                .in_scope(|| content_reader_military::technology::read_folders(layers))
                .map_err(|error| format!("The recording's research folders are unreadable: {error}"))?;
            let world = self
                .catalogue()
                .ok()
                .and_then(|cat| cat.scripted_content().and_then(|c| c.unrecorded_trigger_world()).ok());
            let folders = folder_defs
                .folders
                .into_iter()
                .map(|folder| {
                    let available = match &folder.available {
                        None => Some(true),
                        Some(trigger) => world
                            .as_ref()
                            .and_then(|w| w.evaluate(trigger, crate::triggers::Scopes::empty()).decided().ok()),
                    };
                    dataset::definitions::ResearchFolder { key: folder.key, available }
                })
                .collect();
            let mut entries: std::collections::BTreeMap<String, Vec<TechnologyEntry>> = std::collections::BTreeMap::new();
            let mut unknown_place = None;
            for def in db.definitions {
                if def.database_index.is_none() && unknown_place.is_none() {
                    unknown_place = Some(format!(
                        "technology {} and every later definition have no known place in load order",
                        def.token
                    ));
                }
                entries
                    .entry(def.token.to_ascii_lowercase())
                    .or_default()
                    .push(TechnologyEntry {
                        database_index: def.database_index,
                        presentation: def.presentation,
                        folders: def.folders,
                    });
            }
            let mut unread: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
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
            Ok(TechnologyIndex {
                entries,
                unread,
                stopped,
                unplaced: unplaced.or(unknown_place),
                folders,
            })
        })
    }

    fn doctrines(&self) -> Result<&content_reader_military::doctrines::Database, String> {
        loaded(&self.doctrines, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| content_reader_military::doctrines::read(layers))
                .map_err(|error| format!("The recording's doctrine definitions are unreadable: {error}"))
        })
    }

    fn special_projects(&self) -> Result<&content_reader_military::special_projects::Catalog, String> {
        loaded(&self.special_projects, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| content_reader_military::special_projects::Catalog::read(layers))
                .map_err(|error| format!("The recording's special project definitions are unreadable: {error}"))
        })
    }

    fn faction_upgrades(&self) -> Result<&Arc<content_reader_politics::faction_upgrades::Catalog>, String> {
        loaded(&self.faction_upgrades, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| content_reader_politics::faction_upgrades::cached(layers))
                .map_err(|error| format!("The recording's faction upgrade definitions are unreadable: {error}"))
        })
    }

    fn doctrine_icon(&self, presentation: Result<Option<&content_reader_military::doctrines::Presentation>, String>, token: &str) -> Result<Option<String>, String> {
        match presentation {
            Ok(Some(pres)) if !pres.icon.is_empty() => {
                let sprite = text_of(&pres.icon, "Doctrine sprite")?;
                match self.sprites()?.find(&sprite)? {
                    Some(_) => Ok(Some(sprite)),
                    None => Err(format!("doctrine {token}: sprite {sprite} is not declared in the recording's content")),
                }
            }
            Ok(_) => Ok(None),
            Err(why) => Err(why),
        }
    }
}

fn idea_category_of(category: &content_reader_politics::ideas::IdeaCategory) -> dataset::definitions::IdeaCategory {
    let mut slots: Vec<dataset::definitions::IdeaSlot> = category
        .slots
        .iter()
        .map(|slot| dataset::definitions::IdeaSlot { token: slot.clone(), character: false, seats: 1 })
        .collect();
    for seat in &category.character_slots {
        match slots.iter_mut().find(|slot| slot.character && slot.token == *seat) {
            Some(slot) => slot.seats = slot.seats.saturating_add(1),
            None => slots.push(dataset::definitions::IdeaSlot { token: seat.clone(), character: true, seats: 1 }),
        }
    }
    dataset::definitions::IdeaCategory {
        token: category.name.clone(),
        kind: category.kind.clone(),
        hidden: category.hidden,
        politics_tab: category.politics_tab,
        slots,
    }
}

struct LookChain<'a>(&'a [dataset::definitions::NamingLook]);

impl LookChain<'_> {
    fn look(&self, id: u32) -> Option<&dataset::definitions::NamingLook> {
        self.0.get(usize::try_from(id).ok()?)
    }
}

impl content_reader_country_names::country_names::NamingRows for LookChain<'_> {
    fn appearance(&self, id: u32) -> Result<Option<content_reader_country_names::country_names::NamingAppearance>, String> {
        let overlord = if self.look(id.saturating_add(1)).is_some() { i32::try_from(id.saturating_add(2)).map_err(|_| "the overlord chain is too long".to_owned())? } else { 0 };
        Ok(self.look(id).map(|look| content_reader_country_names::country_names::NamingAppearance {
            name_tag: look.name_tag.clone(),
            cosmetic_tag: look.cosmetic_tag.clone(),
            leader_ideology: look.leader_ideology.clone(),
            overlord,
        }))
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

fn text_of(bytes: &[u8], what: &str) -> Result<String, String> {
    String::from_utf8(bytes.to_vec()).map_err(|_| format!("{what} is not UTF-8"))
}

impl dataset::definitions::DefinitionSource for RecordedDefinitions {
    fn idea(&self, token: &str) -> Result<Option<dataset::definitions::Idea>, String> {
        Ok(self.politics()?.idea(token)?.map(|idea| dataset::definitions::Idea {
            name_key: idea.name.clone().filter(|name| !name.is_empty()),
            law: idea.law,
            slot: idea.group.clone(),
        }))
    }

    fn idea_category(&self, slot: &str) -> Result<Option<String>, String> {
        let (categories, gap) = self.politics()?.ideas.tags.categories();
        match categories.iter().find(|category| category.slots.iter().any(|held| held == slot)) {
            Some(category) => Ok(Some(category.name.clone())),
            None => gap.map_or(Ok(None), |gap| Err(gap.to_string())),
        }
    }

    fn decision(&self, token: &str) -> Result<Option<dataset::definitions::Decision>, String> {
        let decisions = self.decisions()?;
        match decisions.decision(token.as_bytes())? {
            Some(decision) => Ok(Some(dataset::definitions::Decision { category: text_of(&decision.category, "The decision's category")? })),
            None => Ok(None),
        }
    }

    fn focus(&self, token: &str) -> Result<Option<dataset::definitions::Focus>, String> {
        let focuses = loaded(&self.focuses, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| content_reader_focus::focus::read_national(layers))
                .map(|(focuses, _)| focuses)
                .map_err(|error| format!("The recording's national focuses are unreadable: {error}"))
        })?;
        let focus = focuses.get_in(content_reader_focus::focus::Database::National, token).map_err(|gap| format!("focus {token}: {gap}"))?;
        Ok(focus.map(|focus| dataset::definitions::Focus { name_key: focus.localisation.clone() }))
    }

    fn faction_template(&self, template: &str, token_of: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<String>, String> {
        use content_reader_politics::faction_templates::FactionTemplateProducts as _;
        let templates = loaded(&self.templates, || self.layers()?.faction_templates())?;
        let Some(bound) = templates.get(template)? else { return Ok(None) };
        self.bound(bound, token_of).map(Some).map_err(|why| format!("Faction template {template:?}: {why}"))
    }

    fn faction_goal(&self, goal: &str, token_of: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<dataset::definitions::Goal>, String> {
        let goals = self.goals()?;
        let Some(definition) = goals.get(goal)? else { return Ok(None) };
        let name = self.bound(&definition.name, token_of).map_err(|why| format!("Faction goal {goal:?}: {why}"));
        let term = definition.category.as_deref().map(|term| text_of(term, "The faction goal's term")).transpose()?;
        Ok(Some(dataset::definitions::Goal { name, term }))
    }

    fn leader_trait(&self, ordinal: u32) -> Result<Option<dataset::definitions::LeaderTrait>, String> {
        let traits = &self.leaders()?.traits;
        let Some(token) = traits.by_ordinal(ordinal) else { return Ok(None) };
        let sprite = traits.assignment_sprite(token).map_err(str::to_owned)?;
        Ok(Some(dataset::definitions::LeaderTrait { token: token.to_owned(), sprite }))
    }

    fn operation(&self, token: &str) -> Result<Option<dataset::definitions::Operation>, String> {
        let operations = loaded(&self.operations, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| content_reader_military::intelligence::read(layers))
                .map_err(|error| format!("The recording's operations are unreadable: {error}"))
        })?;
        Ok(operations.operation(token)?.map(|operation| dataset::definitions::Operation {
            name_key: operation.name.clone(),
            icon: Some(operation.map_icon.clone()).filter(|icon| !icon.is_empty()),
        }))
    }

    fn strategic_region(&self, id: u32) -> Result<Option<dataset::definitions::StrategicRegion>, String> {
        let regions = loaded(&self.regions, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| strategic_regions(layers))
                .map_err(|error| format!("The recording's strategic regions are unreadable: {error}"))
        })?;
        let Some(region) = regions.regions.get(&id) else { return Ok(None) };
        let sea = self.provinces().map(|provinces| {
            region
                .provinces
                .iter()
                .any(|province| provinces.get(province).is_some_and(|definition| definition.kind == content_reader_map::map::ProvinceKind::Sea))
        });
        Ok(Some(dataset::definitions::StrategicRegion {
            name_key: region.name_key.clone(),
            sea,
            naval_terrain: region.naval_terrain.clone(),
        }))
    }

    fn terrain(&self, name: &str) -> Result<Option<dataset::definitions::Terrain>, String> {
        let terrain = loaded(&self.terrain, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| content_reader_key_names::terrain::read_definitions(layers))
                .map_err(|error| format!("The recording's terrain definitions are unreadable: {error}"))
        })?;
        Ok(terrain.category(name.as_bytes()).map(|at| dataset::definitions::Terrain {
            minimum_seazone_dominance: terrain.categories[at].minimum_seazone_dominance,
        }))
    }

    fn state(&self, id: u32) -> Result<Option<dataset::definitions::State>, String> {
        let states = loaded(&self.states, || {
            let layers = self.layers()?;
            let defines = self.defines()?;
            let provinces = self.provinces()?;
            self.source
                .in_scope(|| content_reader_states::states::read(layers, defines, provinces))
                .map(|(states, _)| states)
                .map_err(|error| format!("The recording's state definitions are unreadable: {error}"))
        })?;
        Ok(states.get(id).map(|state| dataset::definitions::State { name_key: state.name_key.clone() }))
    }

    fn building(&self, token: &str) -> Result<Option<dataset::definitions::Building>, String> {
        let buildings = self.buildings()?;
        Ok(buildings.by_token(token).map_err(|error| error.to_string())?.map(building_of))
    }

    fn rocket_building(&self) -> Result<Option<dataset::definitions::Building>, String> {
        let buildings = self.buildings()?;
        let keys: Vec<&String> = buildings
            .declaration_order
            .iter()
            .filter(|key| buildings.factory_flags.get(*key).is_some_and(|flags| flags.rocket()) || buildings.ambiguous_factory_types.contains(*key))
            .collect();
        match keys.as_slice() {
            [] => Ok(None),
            [key] => {
                if buildings.ambiguous_factory_types.contains(*key) || buildings.repeated_types.contains_key(*key) {
                    return Err(format!("{key}: repeated Rocket building definition is ambiguous"));
                }
                Ok(buildings.types.get(*key).map(building_of))
            }
            many => Err(format!("{} content building definitions can classify Rocket production; the source name is not known", many.len())),
        }
    }

    fn define_fixed5(&self, section: &str, name: &str) -> Result<i64, String> {
        self.defines()?.fixed5(section, name).map_err(|error| error.to_string())
    }

    fn define_i32(&self, section: &str, name: &str) -> Result<i32, String> {
        let defines = self.defines()?;
        let _ = defines.number(section, name).map_err(|error| error.to_string())?;
        defines.int32(section, name).map_err(|error| error.to_string())
    }

    fn leader_skill_cost(&self, skill: i32, category: i32) -> Result<Option<i32>, String> {
        let skills = &self.leaders()?.skills;
        if !skills.conditions().is_empty() {
            let conditions: Vec<String> = skills.conditions().iter().map(|condition| format!("{} at {}", condition.modifier, condition.place)).collect();
            return Err(format!("Leader skill levels depend on an unrecorded modifier registry: {}", conditions.join("; ")));
        }
        skills
            .next_required_experience(skill, category)
            .ok_or_else(|| format!("Leader skill levels are unsupported: {}", skills.warnings().join("; ")))
    }

    fn sprite(&self, name: &str) -> Result<Option<dataset::definitions::Sprite>, String> {
        let sprites = self.sprites()?;
        Ok(sprites.find(name)?.map(|sprite| dataset::definitions::Sprite {
            texture: sprite.texture.clone(),
            frames: sprite.frames,
        }))
    }

    fn ideology(&self, token: &str) -> Result<Option<dataset::definitions::Ideology>, String> {
        let ideologies = loaded(&self.ideologies, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| content_reader_key_names::ideologies::read(layers))
                .map(|(ideologies, _)| ideologies)
                .map_err(|error| format!("The recording's ideology definitions are unreadable: {error}"))
        })?;
        let found = ideologies.get(token).map_err(|gap| format!("Ideology {token}: {gap}"))?;
        let Some(group) = found else { return Ok(None) };
        let (groups, _) = ideologies.groups();
        let order = groups
            .iter()
            .position(|candidate| candidate.token.eq_ignore_ascii_case(&group.token))
            .and_then(|at| u32::try_from(at).ok())
            .unwrap_or(u32::MAX);
        let color = group
            .color
            .as_ref()
            .map(|rgba| {
                let byte = |channel: f32| (channel.clamp(0.0, 1.0) * 255.0).round() as u8;
                [byte(rgba[0]), byte(rgba[1]), byte(rgba[2])]
            })
            .map_err(Clone::clone);
        Ok(Some(dataset::definitions::Ideology {
            name_key: group.token.clone(),
            color,
            order,
        }))
    }

    fn power_balance(&self, token: &str) -> Result<Option<dataset::definitions::PowerBalance>, String> {
        let balances = loaded(&self.power_balances, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| content_reader_politics::power_balance::read_descriptions(layers))
                .map_err(|error| format!("The recording's power balance definitions are unreadable: {error}"))
        })?;
        let Some(def) = balances.definition(token.as_bytes()) else { return Ok(None) };
        let side = |bytes: &[u8], what: &str| {
            if bytes.is_empty() {
                Ok(None)
            } else {
                text_of(bytes, what).map(Some)
            }
        };
        let left = side(&def.left, "The power balance's left side")?;
        let right = side(&def.right, "The power balance's right side")?;
        let ranges = balances
            .ranges(token.as_bytes())
            .unwrap_or_default()
            .iter()
            .map(|range| {
                let id = if range.id.is_empty() {
                    String::new()
                } else {
                    text_of(&range.id, "The power balance range's id")?
                };
                Ok::<_, String>(dataset::definitions::PowerBalanceRange { id, min: range.min, max: range.max })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Some(dataset::definitions::PowerBalance { left, right, ranges }))
    }

    fn sub_unit(&self, token: &str) -> Result<Option<dataset::definitions::SubUnit>, String> {
        let units = self.sub_units()?;
        let index = match units.get(token) {
            content_reader_script::sub_units::SubUnit::Index(index) => index,
            content_reader_script::sub_units::SubUnit::Unknown => return Ok(None),
            content_reader_script::sub_units::SubUnit::Uncertain(why) => return Err(format!("Sub-unit {token}: {why}")),
        };
        let registered = units
            .name(index)
            .transpose()?
            .ok_or_else(|| format!("Sub-unit {token}: registered name unavailable"))?;
        let order = units
            .in_content_order()
            .position(|candidate| candidate.eq_ignore_ascii_case(registered.as_bytes()))
            .and_then(|at| u32::try_from(at).ok())
            .unwrap_or(index);
        let group = units.group(registered.as_bytes())?.map(str::to_owned);
        let naval = units.naval(registered.as_bytes());
        let naval_order = self.naval_orders().ok().and_then(|orders| orders.get(&registered.to_ascii_lowercase()).copied());
        let requirements = self.sub_unit_needs()?.get(registered).map(<[_]>::to_vec).unwrap_or_default();
        Ok(Some(dataset::definitions::SubUnit {
            group,
            order,
            naval,
            naval_order,
            requirements,
        }))
    }

    fn equipment_archetype(&self, token: &str) -> Result<Option<String>, String> {
        let equipment = self.equipment()?;
        match content_reader_key_names::unit_leader::needs::archetype(equipment, token) {
            Some(result) => result.map(Some).map_err(|error| error.to_string()),
            None => Ok(None),
        }
    }

    fn air_archetype_order(&self, archetype: &str) -> Result<Option<u32>, String> {
        Ok(self.air_orders()?.get(&archetype.to_ascii_lowercase()).copied())
    }

    fn variant_icon(&self, query: &dataset::definitions::VariantIconQuery) -> Result<Option<dataset::definitions::Picture>, String> {
        if let Some(known) = self.variant_icons.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(query) {
            return known.clone();
        }
        let icons = self.icons()?;
        let shown = self.source.in_scope(|| crate::products::equipment_icon::query_icon(icons, query)).map(|icon| {
            icon.map(|icon| match icon {
                crate::products::equipment_icon::Icon::Sprite(name) => dataset::definitions::Picture::Sprite(name),
                crate::products::equipment_icon::Icon::Path(path) => dataset::definitions::Picture::Path(path),
            })
        });
        self.variant_icons.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(query.clone(), shown.clone());
        shown
    }

    fn equipment_type_icon(&self, archetype: &str, tag: Option<&str>) -> Result<Option<String>, String> {
        let sprites = self.sprites()?;
        let tag = tag.filter(|t| !t.is_empty());
        let probe = |name: &str| -> Result<Option<String>, String> {
            if let Some(tag) = tag {
                let candidate = format!("GFX_{tag}_{name}_medium");
                if sprites.find(&candidate)?.is_some() {
                    return Ok(Some(candidate));
                }
            }
            let generic = format!("GFX_{name}_medium");
            if sprites.find(&generic)?.is_some() {
                return Ok(Some(generic));
            }
            Ok(None)
        };
        if let Some(found) = probe(archetype)? {
            return Ok(Some(found));
        }
        let equipment = self.equipment()?;
        if let Some(at) = equipment.get(archetype) {
            for child in &equipment.equipment {
                if child.is_archetype || child.archetype != Some(at) {
                    continue;
                }
                if let Ok(name) = child.name_str()
                    && let Some(found) = probe(name)?
                {
                    return Ok(Some(found));
                }
            }
        }
        Ok(None)
    }

    fn gui_button_tooltip(&self, window: &str, button: &str) -> Result<Option<String>, String> {
        let guis = self.guis()?;
        let mut warnings = Vec::new();
        content_reader_gui::gui::native::window_button_tooltip(guis, window, button, &mut warnings)
            .map(Some)
            .map_err(|error| error.to_string())
    }

    fn idea_name(&self, query: dataset::definitions::IdeaNameQuery<'_>) -> Result<Option<dataset::definitions::IdeaName>, String> {
        let politics = self.politics()?;
        if politics.idea(query.token)?.is_none() {
            return Ok(None);
        }
        let localisation = self.localisation()?;
        let civil_war = match query.civil_war {
            Some(flag) => Ok(flag),
            None => Err("whether the country is in a civil war is not recorded"),
        };
        let country = dashboard_text::idea_names::IdeaCountry {
            tag: query.tag,
            slot: query.slot,
            look: Some(dashboard_text::idea_names::CountryLook {
                name_tag: query.name_tag,
                original_or_own_tag: Ok(query.original_or_own_tag),
                cosmetic_tag: query.cosmetic_tag,
                civil_war,
            }),
        };
        match dashboard_text::idea_names::idea_name(&politics.ideas, &politics.names, localisation, query.token, country)? {
            dashboard_text::idea_names::IdeaName::Key(key) => Ok(Some(dataset::definitions::IdeaName::Key(key))),
            dashboard_text::idea_names::IdeaName::Generated(name) => Ok(Some(dataset::definitions::IdeaName::Generated(name))),
        }
    }

    fn leader_trait_name_key(&self, token: &str, tag: &str) -> Result<Option<String>, String> {
        let traits = &self.leaders()?.traits;
        let localisation = self.localisation()?;
        traits
            .name_key(token, tag, |key| localisation.get(key).is_some())
            .map_err(str::to_owned)
    }

    fn decision_name_key(&self, token: &str, tag: &str, cosmetic: &str, ruling_group: &str) -> Result<Option<String>, String> {
        let decisions = self.decisions()?;
        let Some(decision) = decisions.decision(token.as_bytes())? else { return Ok(None) };
        let localisation = self.localisation()?;
        decision
            .name_key(tag, cosmetic, ruling_group, |key| localisation.get(key).is_some())
            .map(Some)
    }

    fn faction_goal_icon(&self, goal: &str) -> Result<Option<String>, String> {
        let goals = self.goals()?;
        let Some(definition) = goals.get(goal)? else { return Ok(None) };
        let Some(group) = definition.group.as_deref() else {
            return Err(format!("Faction goal {goal:?} artwork: group is not authored"));
        };
        let group = text_of(group, "Faction goal artwork group")?;
        let sprite = format!("GFX_{group}");
        match self.sprites()?.find(&sprite)? {
            Some(_) => Ok(Some(sprite)),
            None => Err(format!("Faction goal {goal:?} artwork: sprite {sprite} is not declared in the recording's content")),
        }
    }

    fn gui_icon_sprite(&self, window: &str, icon: &str) -> Result<Option<String>, String> {
        let guis = self.guis()?;
        let mut warnings = Vec::new();
        content_reader_gui::gui::native::window_icon_sprite(guis, window, icon, &mut warnings)
            .map(Some)
            .map_err(|error| error.to_string())
    }

    fn leader_trait_required(&self, token: &str) -> Result<Option<i32>, String> {
        Ok(self.leaders()?.traits.get(token).map(|trait_def| trait_def.required_experience()))
    }

    fn country_name_with(&self, chain: &[dataset::definitions::NamingLook], suffix: &str) -> Result<String, String> {
        use content_reader_country_names::country_names::{CountryNames, naming_operands};
        if chain.is_empty() {
            return Err("No country is named".to_owned());
        }
        let rows = LookChain(chain);
        let mut operands = std::collections::BTreeMap::new();
        for (slot, look) in (0_u32..).zip(chain) {
            operands.insert(slot, naming_operands(&rows, slot, look.tag.as_bytes()));
        }
        CountryNames::of_operands(self.localisation()?, operands).name_with(0, suffix)
    }

    fn war_goal_name_prefix(&self, goal_type: &str) -> Result<String, String> {
        self.catalogue()?.war_names()?.prefix(goal_type).map(str::to_owned)
    }

    fn event(&self, token: &str) -> Result<Option<dataset::definitions::Event>, String> {
        let events = self.catalogue()?.event_index();
        let found = self.source.in_scope(|| events.get(token.as_bytes()))?;
        if let Some(reason) = &found.refused {
            return Err(reason.clone());
        }
        let key_text = |key: Result<Option<&[u8]>, String>, what: &str| -> Result<Option<String>, String> {
            match key {
                Ok(None) => Ok(None),
                Ok(Some(bytes)) => text_of(bytes, what).map(Some),
                Err(why) => Err(why),
            }
        };
        let title_key = key_text(found.sole_title_key(), &format!("Event {token} title localisation key"));
        let description_key = key_text(found.sole_description_key(), &format!("Event {token} description localisation key"));
        let picture = if found.picture.is_empty() {
            Ok(None)
        } else {
            text_of(&found.picture, &format!("Event {token} picture key")).and_then(|pic| {
                match self.sprites().and_then(|sprites| sprites.find(&pic)) {
                    Ok(Some(_)) => Ok(Some(pic)),
                    Ok(None) => Err(format!("Event {token}: picture {pic} is undeclared")),
                    Err(why) => Err(why),
                }
            })
        };
        let option_keys = found
            .option_names
            .iter()
            .enumerate()
            .map(|(ordinal, bytes)| {
                if bytes.is_empty() {
                    Ok(None)
                } else {
                    text_of(bytes, &format!("Event {token} option {ordinal} localisation key")).map(Some)
                }
            })
            .collect();
        Ok(Some(dataset::definitions::Event {
            title_key,
            description_key,
            picture,
            option_keys,
        }))
    }

    fn decision_icon(&self, token: &str) -> Result<Option<String>, String> {
        let decisions = self.decisions()?;
        let Some(definition) = decisions.decision(token.as_bytes())? else { return Ok(None) };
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
        let sprites = self.sprites()?;
        for name in &candidates {
            if sprites.find(name)?.is_some() {
                return Ok(Some(name.clone()));
            }
        }
        Err(selected.err().unwrap_or_else(|| format!("no sprite of {} is declared in the recording's content", candidates.join(", "))))
    }

    fn division_name_group(&self, group: &[u8], order: i32, ordered: bool) -> Result<String, String> {
        let name = self.division_names()?.resolve(group, order, ordered)?;
        crate::catalogue::plain_text(&name)
    }

    fn medal(&self, ordinal: i32, token: &str) -> Result<Option<dataset::definitions::Medal>, String> {
        let medals = self.medals()?;
        if let Some(why) = medals.refusals.first() {
            return Err(why.clone());
        }
        let target = content_reader_parser::parser::c_string(token.as_bytes());
        let Some(definition) = ordinal
            .checked_sub(1)
            .and_then(|at| usize::try_from(at).ok())
            .and_then(|at| medals.definitions.get(at))
            .filter(|medal| medal.name.eq_ignore_ascii_case(target))
        else {
            return Ok(None);
        };
        let icon = match definition.icon.as_deref().filter(|icon| !icon.is_empty()) {
            Some(bytes) => Some(text_of(bytes, "The medal's icon")?),
            None => None,
        };
        Ok(Some(dataset::definitions::Medal { icon, frame: definition.frame.unwrap_or(1).saturating_sub(1) }))
    }

    fn define_fixed5_array(&self, section: &str, name: &str) -> Result<Vec<i64>, String> {
        self.defines()?.fixed5_array(section, name).map_err(|error| error.to_string())
    }

    fn focus_details(&self, token: &str, continuous: bool, tag: Option<&str>) -> Result<Option<dataset::definitions::FocusDetails>, String> {
        let db = if continuous {
            content_reader_focus::focus::Database::Continuous
        } else {
            content_reader_focus::focus::Database::National
        };
        let focuses = self.focuses_in(continuous)?;
        let Some(def) = focuses.get_in(db, token).map_err(|gap| format!("focus {token}: {gap}"))? else {
            return Ok(None);
        };
        let duration_fixed5 = if continuous {
            Ok(None)
        } else if let Some(cost) = def.cost {
            self.defines()
                .and_then(|defines| defines.number("NFocus", "FOCUS_POINT_DAYS").map_err(|error| error.to_string()))
                .map(|point_days| dataset::definitions::focus_duration_fixed5(cost, point_days))
        } else {
            Ok(None)
        };
        let icon = match self.sprites() {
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
                    match def.icon(None, |trigger| {
                        if trigger.is_empty() {
                            Ok(true)
                        } else {
                            Err(format!("focus {token}: icon depends on triggers whose historical operands are not read"))
                        }
                    }) {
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
        Ok(Some(dataset::definitions::FocusDetails {
            name_key: def.localisation.clone(),
            duration_fixed5,
            icon,
        }))
    }

    fn idea_categories(&self) -> Result<dataset::definitions::IdeaCategories, String> {
        let (categories, gap) = self.politics()?.ideas.tags.categories();
        Ok(dataset::definitions::IdeaCategories {
            categories: categories.iter().map(idea_category_of).collect(),
            gap: gap.map(ToString::to_string),
        })
    }

    fn idea_category_info(&self, name: &str) -> Result<Option<dataset::definitions::IdeaCategory>, String> {
        self.politics()?
            .ideas
            .tags
            .resolve(name)
            .map(|found| found.map(idea_category_of))
            .map_err(|gap| gap.to_string())
    }

    fn idea_icon(&self, token: &str, character: Option<&str>, tag: Option<&str>) -> Result<Option<dataset::definitions::IconAsset>, String> {
        let politics = self.politics()?;
        let idea = politics.idea(token)?;
        let sprites = self.sprites()?;
        if let Some(idea) = idea {
            for name in idea.sprite_candidates(tag) {
                if sprites.find(&name)?.is_some() {
                    return Ok(Some(dataset::definitions::IconAsset::Sprite(name)));
                }
            }
            return Ok(None);
        }
        let role = politics.advisor(token).ok().flatten();
        let advisor = character.filter(|text| !text.is_empty()).or_else(|| role.map(|role| role.character.as_str()));
        if let Some(script_token) = advisor
            && let Some(info) = self.character_info(script_token)?
        {
            match info.small_portrait {
                Ok(Some(asset)) => return Ok(Some(asset)),
                Err(why) => return Err(why),
                Ok(None) => {}
            }
        }
        let fallback = format!("GFX_idea_{token}");
        Ok(sprites.find(&fallback)?.map(|_| dataset::definitions::IconAsset::Sprite(fallback)))
    }

    fn idea_description_key(&self, token: &str) -> Result<Option<String>, String> {
        let politics = self.politics()?;
        let idea = politics.idea(token)?;
        let localisation = self.localisation()?;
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

    fn character_info(&self, script_token: &str) -> Result<Option<dataset::definitions::CharacterInfo>, String> {
        use content_reader_key_names::characters::{Authored, PORTRAIT_ROLES, PORTRAIT_SIZES};
        let characters = &self.politics()?.characters;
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
            Ok(Some(Authored::Ambiguous(keys))) => Err(format!(
                "character {script_token}: alternatives name different keys ({})",
                keys.iter().cloned().collect::<Vec<_>>().join(", ")
            )),
        };
        let small_portrait = match portrait_lookup {
            Err(gap) => Err(gap.to_string()),
            Ok(None) => Ok(None),
            Ok(Some(portraits)) => {
                let mut resolved = Ok(None);
                for role in PORTRAIT_ROLES {
                    match portraits.get(&(role.to_owned(), PORTRAIT_SIZES[0].to_owned())) {
                        Some(Authored::Asset(name)) => {
                            resolved = match self.sprites().and_then(|sprites| sprites.find(name)) {
                                Ok(Some(_)) => Ok(Some(dataset::definitions::IconAsset::Sprite(name.clone()))),
                                Ok(None) if name.starts_with("GFX_") => {
                                    Err(format!("character {script_token}: portrait sprite {name} is not declared in the recording's content"))
                                }
                                Ok(None) => Ok(Some(dataset::definitions::IconAsset::Texture(name.clone()))),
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
        Ok(Some(dataset::definitions::CharacterInfo { name_key, small_portrait }))
    }

    fn advisor_character(&self, idea_token: &str) -> Result<Option<dataset::definitions::AdvisorRole>, String> {
        self.politics()?
            .advisor(idea_token)
            .map(|found| found.map(|role| dataset::definitions::AdvisorRole { character: role.character.clone(), slot: role.slot.clone() }))
    }

    fn province_strategic_region(&self, province: u32) -> Result<Option<u32>, String> {
        self.province_regions()?.get(&province).cloned().transpose()
    }

    fn province_state(&self, province: u32) -> Result<Option<u32>, String> {
        self.province_states()?.get(&province).cloned().transpose()
    }

    fn research_folders(&self) -> Result<Vec<dataset::definitions::ResearchFolder>, String> {
        Ok(self.technologies()?.folders.clone())
    }

    fn technology_details(&self, token: &str, database_index: Option<u32>) -> Result<Option<dataset::definitions::TechnologyDetails>, String> {
        let index = self.technologies()?;
        let Some(entry) = index.lookup(token, database_index)? else {
            return Ok(None);
        };
        let name_key = match &entry.presentation {
            Err(why) => Err(why.clone()),
            Ok(presentation) => {
                let world = self
                    .catalogue()
                    .and_then(|cat| cat.scripted_content().and_then(|c| c.unrecorded_trigger_world()));
                let equipment = self.equipment().ok();
                let children = presentation.children(
                    |body| {
                        world
                            .as_ref()
                            .map_err(Clone::clone)?
                            .evaluate(body, crate::triggers::Scopes::empty())
                            .decided()
                    },
                    |child| {
                        let database = equipment.ok_or_else(|| "native equipment database is unavailable".to_owned())?;
                        let enabled = world
                            .as_ref()
                            .map(|w| {
                                engine_dlc_features::dlc_feature_state::NAME_MASKS
                                    .iter()
                                    .any(|(name, mask)| mask & (1 << 7) != 0 && w.has_dlc(name))
                            })
                            .map_err(Clone::clone);
                        database
                            .technology_child(child, enabled)?
                            .map(|eq| eq.name_str().map(str::to_owned).map_err(|e| e.to_string()))
                            .transpose()
                    },
                );
                children.map(|mut list| if list.len() == 1 { list.remove(0) } else { presentation.template.clone() })
            }
        };
        let folder = index.resolve_folder(token, &entry.folders);
        let sprite_name = format!("GFX_{token}_medium");
        let icon = self.sprites().and_then(|sprites| sprites.find(&sprite_name)).map(|found| found.map(|_| sprite_name));
        Ok(Some(dataset::definitions::TechnologyDetails { name_key, folder, icon }))
    }

    fn doctrine_folders(&self) -> Result<Vec<String>, String> {
        let db = self.doctrines()?;
        let _ = db.folder_presentation(b"")?;
        let mut out = Vec::with_capacity(db.folder_order.len());
        for token in &db.folder_order {
            if let Some(pres) = db.folder_presentations.get(token) {
                out.push(text_of(&pres.token, "Doctrine folder token")?);
            }
        }
        Ok(out)
    }

    fn doctrine_folder(&self, token: &str) -> Result<Option<dataset::definitions::DoctrineFolderInfo>, String> {
        let db = self.doctrines()?;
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
        let icon = self.doctrine_icon(presentation, token);
        Ok(Some(dataset::definitions::DoctrineFolderInfo { name_key, icon }))
    }

    fn doctrine_grand(&self, token: &str) -> Result<Option<dataset::definitions::DoctrineChoice>, String> {
        let db = self.doctrines()?;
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
        let icon = self.doctrine_icon(presentation, token);
        Ok(Some(dataset::definitions::DoctrineChoice { name_key, icon }))
    }

    fn doctrine_track_name_key(&self, grand_token: &str, track_ordinal: usize) -> Result<Option<String>, String> {
        let db = self.doctrines()?;
        let _ = db.presentation(0, grand_token.as_bytes())?;
        let key = content_reader_parser::tokens::Token::c_str(grand_token.as_bytes());
        let Some(grand) = db.tactic_sources.grand.get(&key) else {
            return Ok(None);
        };
        let Some(track_token) = grand.tracks.get(track_ordinal) else {
            return Ok(None);
        };
        let Some(name) = db.tracks.get(track_token) else {
            return Ok(None);
        };
        if let Some(why) = &name.refusal {
            return Err(why.clone());
        }
        if name.value.is_empty() {
            return Ok(None);
        }
        text_of(&name.value, "Doctrine track name key").map(Some)
    }

    fn doctrine_sub(&self, token: &str) -> Result<Option<dataset::definitions::DoctrineSubInfo>, String> {
        let db = self.doctrines()?;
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
        let icon = self.doctrine_icon(presentation, token);
        let rewards = match source {
            None => Err("The subdoctrine's rewards are not in the content".to_owned()),
            Some(source) => {
                let default_reward = self
                    .defines()
                    .and_then(|d| d.fixed5("NDoctrines", "DEFAULT_REWARD_MASTERY").map_err(|error| error.to_string()));
                let mut list = Vec::with_capacity(source.rewards.len());
                for reward in &source.rewards {
                    let reward_token = text_of(content_reader_parser::parser::c_string(&reward.token), "Doctrine reward token")?;
                    let sub_clean = text_of(content_reader_parser::parser::c_string(token.as_bytes()), "Subdoctrine token")?;
                    let reward_key = format!("{sub_clean}_{reward_token}");
                    let threshold_fixed5 = if reward.mastery == 0 {
                        default_reward.clone()
                    } else {
                        Ok(reward.mastery)
                    };
                    list.push(dataset::definitions::DoctrineReward {
                        token: reward_token,
                        name_key: reward_key,
                        threshold_fixed5,
                    });
                }
                Ok(list)
            }
        };
        Ok(Some(dataset::definitions::DoctrineSubInfo {
            choice: dataset::definitions::DoctrineChoice { name_key, icon },
            rewards,
        }))
    }

    fn special_project(&self, token: &str, tag: Option<&str>) -> Result<Option<dataset::definitions::SpecialProjectInfo>, String> {
        const PLACEHOLDER_ICON: &str = "GFX_PLACEHOLDER_sp_project_icon";
        let catalog = self.special_projects()?;
        if let Some(why) = &catalog.unsettled {
            return Err(why.clone());
        }
        let Some(definition) = catalog.projects.get(token) else {
            return Ok(None);
        };
        if let Some(why) = &definition.refusal {
            return Err(why.clone());
        }
        let localisation = self.localisation()?;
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
        let icon = match self.sprites() {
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
        Ok(Some(dataset::definitions::SpecialProjectInfo {
            name_key,
            specialization,
            specialization_key,
            icon,
        }))
    }

    fn faction_goal_details(&self, goal: &str, token_of: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<dataset::definitions::FactionGoalDetails>, String> {
        let goals = self.goals()?;
        let Some(definition) = goals.get(goal)? else { return Ok(None) };
        let name = self.bound(&definition.name, token_of).map_err(|why| format!("Faction goal {goal:?}: {why}"));
        let description = if definition.description.is_empty() {
            Ok(None)
        } else {
            self.bound(&definition.description, token_of)
                .map(|text| (!text.is_empty()).then_some(text))
                .map_err(|why| format!("Faction goal {goal:?} description: {why}"))
        };
        let term = definition.category.as_deref().map(|term| text_of(term, "The faction goal's term")).transpose()?;
        let term_name = term.as_deref().and_then(|category| {
            let key = category.to_ascii_uppercase();
            let loc = self.localisation().ok()?;
            loc.get(&key)?;
            crate::catalogue::localised(loc, &key, crate::catalogue::View::Plain).ok().filter(|name| !name.is_empty())
        });
        Ok(Some(dataset::definitions::FactionGoalDetails { name, description, term, term_name }))
    }

    fn faction_upgrade_name_key(&self, token: &str) -> Result<Option<String>, String> {
        let catalog = self.faction_upgrades()?;
        let def = catalog.upgrade(token.as_bytes())?;
        match def.name.as_deref() {
            Some(bytes) => text_of(bytes, "The faction upgrade's name key").map(Some),
            None => Ok(Some(token.to_owned())),
        }
    }

    fn faction_upgrade_group_name_key(&self, token: &str) -> Result<Option<String>, String> {
        let catalog = self.faction_upgrades()?;
        let def = catalog.group(token.as_bytes())?;
        let key = def.name.as_deref().ok_or_else(|| format!("Faction upgrade group {token}: authored name is unavailable"))?;
        text_of(key, "The faction upgrade group's name key").map(Some)
    }

    fn province_terrain(&self, province: u32) -> Result<Option<String>, String> {
        self.province_terrains()?.get(&province).cloned().transpose()
    }

    fn digest(&self, hash: &mut blake3::Hasher) {
        let language = recorded_language(self.source.replay_ref());
        hash.update(b"recorded-definitions/v2");
        hash.update(&(language.len() as u64).to_le_bytes());
        hash.update(language.as_bytes());
    }
}

pub fn definitions(source: &Arc<Source>, content: Option<&ContentOptions>) -> dataset::definitions::Definitions {
    let Some(content) = content else {
        return dataset::definitions::Definitions::unavailable("The recording's content definitions were not opened for this bake");
    };
    dataset::definitions::Definitions::with_source(Arc::new(RecordedDefinitions::new(Arc::clone(source), content.clone())))
}

pub fn recorded_language(replay: &replay::campaign::Replay) -> String {
    let language = &replay.identity.language;
    language.strip_prefix("l_").unwrap_or(language).to_owned()
}

pub fn check_verification(
    context: &str,
    state: &Verification,
    allow_unverified: bool,
    warnings: &mut Vec<String>,
) -> io::Result<()> {
    let reason = match state {
        Verification::Verified { .. } => return Ok(()),
        Verification::Unverified { reason, .. } => reason.as_str(),
        Verification::Unchecked => "the collector did not verify the loaded content roster",
    };
    if !allow_unverified {
        return Err(invalid(format!(
            "{context} has unverified content: {reason}; --allow-unverified-content permits viewing with a persistent warning"
        )));
    }
    warnings.push(format!("UNVERIFIED CONTENT — {context}: {reason}"));
    Ok(())
}

pub fn strategic_regions(
    layers: &content_reader_layers::ResolvedLayers,
) -> io::Result<Arc<content_reader_regions::regions::StrategicRegions>> {
    layers
        .derived::<crate::catalogue::CachedResult<content_reader_regions::regions::StrategicRegions>>()
        .get_or_init(|| content_reader_regions::regions::read(layers))
}

pub fn check_replay(
    replay: &replay::campaign::Replay,
    allow_unverified: bool,
    warnings: &mut Vec<String>,
) -> io::Result<()> {
    check_verification(
        "recording",
        &replay.identity.verification,
        allow_unverified,
        warnings,
    )?;
    for session in &replay.sessions {
        check_verification(
            "session",
            &session.identity.verification,
            allow_unverified,
            warnings,
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {

    #[test]
    fn recorded_definitions_are_read_from_the_recordings_own_content() {
        crate::test_fixtures::game::enter();
        let root = std::env::temp_dir().join(format!("bp-definitions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (path, options) = crate::test_fixtures::recording_with_facts(
            &root,
            &[
                ("common/defines/zz.lua", "NDefines={NGame={MAX_SCRIPTED_LOC_RECURSION=23},NCharacter={OFFICER_CORP_ADVISOR_ENTRIES_IN_MENU={}}}"),
                ("common/idea_tags/zz.txt", "idea_categories = { zz_council = { slot = zz_seat } }"),
                ("common/ideas/zz.txt", "ideas = { zz_seat = { zz_quill_act = { name = ZZ_QUILL_NAME } zz_ink_act = { } } }"),
                ("common/decisions/categories/zz.txt", "ZZ_INK_MATTERS={}"),
                ("common/decisions/zz.txt", "ZZ_INK_MATTERS={ zz_buy_ink={allowed={always=yes}} }"),
                ("common/national_focus/zz.txt", "focus_tree = { id = zz_tree focus = { id = zz_inkwell_focus cost = 5 } }"),
                ("common/factions/templates/zz.txt", "zz_pact={name={localization_key=ZZ_PACT_ROOT ID=token:zz_first}} zz_scripted={name=ZZ_SCRIPTED_PACT}"),
                ("common/factions/goals/zz.txt", "zz_goal = { name = ZZ_GOAL_NAME category = medium_term }"),
                ("localisation/english/zz_l_english.yml", "\u{feff}l_english:\n ZZ_PACT_ROOT:0 \"Pact of $ID$\"\n ZZ_SCRIPTED_PACT:0 \"[ROOT.GetName] Pact\"\n ZZ_GOAL_NAME:0 \"Quills for all\"\n"),
            ],
        );
        let key = crate::SourceKey { source_id: "definitions-test".into(), revision: path.display().to_string() };
        let source = std::sync::Arc::new(crate::Source::open_choosing(key, path, &std::collections::BTreeMap::new(), &std::sync::atomic::AtomicBool::new(false)).unwrap());
        let definitions = super::definitions(&source, Some(&options));
        let idea = definitions.idea("zz_quill_act").unwrap().unwrap();
        assert_eq!((idea.name_key.as_deref(), idea.law, idea.slot.as_str()), (Some("ZZ_QUILL_NAME"), false, "zz_seat"));
        assert_eq!(definitions.idea("zz_ink_act").unwrap().unwrap().name_key, None, "an idea with no name of its own is named by its token");
        assert_eq!(definitions.idea("zz_absent").unwrap(), None);
        assert_eq!(definitions.idea_category("zz_seat").unwrap().as_deref(), Some("zz_council"));
        assert_eq!(definitions.idea_category("zz_nowhere").unwrap(), None);
        assert_eq!(definitions.decision("zz_buy_ink").unwrap().map(|decision| decision.category).as_deref(), Some("zz_ink_matters"));
        assert_eq!(definitions.decision("zz_absent").unwrap(), None);
        assert_eq!(definitions.focus("zz_inkwell_focus").unwrap().map(|focus| focus.name_key).as_deref(), Some("zz_inkwell_focus"));
        assert_eq!(definitions.focus("zz_absent").unwrap(), None);

        let asked = std::cell::RefCell::new(Vec::new());
        let mut token_of = |name: &[u8]| {
            asked.borrow_mut().push(name.to_vec());
            Ok(Some(31))
        };
        let recorded = super::RecordedDefinitions::new(std::sync::Arc::clone(&source), options);
        use dataset::definitions::DefinitionSource as _;
        assert_eq!(recorded.faction_template("zz_pact", &mut token_of), Ok(Some("Pact of 31".to_owned())));
        assert_eq!(*asked.borrow(), [b"zz_first".to_vec()], "a bound token argument is looked up by its spelling");
        let scripted = recorded.faction_template("zz_scripted", &mut token_of).unwrap_err();
        assert!(scripted.contains("[ROOT.GetName]"), "a scripted name is refused by name: {scripted}");
        assert_eq!(recorded.faction_template("zz_absent", &mut token_of), Ok(None));
        let goal = recorded.faction_goal("zz_goal", &mut token_of).unwrap().unwrap();
        assert_eq!((goal.name, goal.term.as_deref()), (Ok("Quills for all".to_owned()), Some("medium_term")));

        let unopened = super::definitions(&source, None).idea("zz_quill_act").unwrap_err();
        assert!(unopened.contains("not opened"), "{unopened}");
        drop(source);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn recorded_place_building_define_skill_and_sprite_definitions_are_read_from_the_recordings_own_content() {
        crate::test_fixtures::game::enter();
        let root = std::env::temp_dir().join(format!("bp-defs-places-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (path, options) = crate::test_fixtures::recording_with_facts(
            &root,
            &[
                ("common/defines/zz.lua", "NDefines={NBuildings={MAX_BUILDING_LEVELS=19},NNavy={DOMINANCE_CONTROLLED_THRESHOLD_RATIO=0.73},NOperatives={OPERATIVE_CAPTURE_DURATION_IN_DAYS=47}}"),
                ("map/default.map", "definitions = \"definition.csv\"\nprovinces = \"provinces.bmp\"\nterrain = \"terrain.bmp\"\nrivers = \"rivers.bmp\"\nheightmap = \"heightmap.bmp\"\ntree_definition = \"trees.bmp\"\n"),
                ("map/definition.csv", "0;0;0;0;land;false;unknown;0\n1;10;0;0;sea;false;ocean;0\n2;20;0;0;land;true;plains;1\n"),
                ("map/strategicregions/01_zz.txt", "strategic_region={ id=1 name=\"ZZ_SEA_ONE\" provinces={ 1 } naval_terrain=zz_shoals }\nstrategic_region={ id=2 name=\"ZZ_LAND_TWO\" provinces={ 2 } }\n"),
                ("common/terrain/00_zz.txt", "categories={ ocean={ minimum_seazone_dominance=137 } zz_shoals={ minimum_seazone_dominance=61 } }\n"),
                ("history/states/10-zz.txt", "state={ id=10 name=\"ZZ_STATE_TEN\" provinces={ 2 } }\n"),
                ("common/buildings/00_zz.txt", "buildings={ zz_rocket_pad={ rocket_production=1 icon_frame=4 special_icon=GFX_zz_rocket } rail_way={ icon_frame=7 } }\n"),
                ("common/unit_leader/00_zz.txt", "leader_traits={ zz_sharp_eye={ type=operative } }\nleader_skills={ 1={ type=operative cost=100 } 2={ type=operative cost=250 } }\n"),
                ("common/operations/00_zz.txt", "zz_op_heist={ name=ZZ_OP_HEIST_NAME map_icon=GFX_zz_op_icon }\n"),
                ("interface/zz_sprites.gfx", "spriteTypes={ spriteType={ name=\"GFX_KQA_ace_Vex_Tarn\" texturefile=\"gfx/aces/vex.dds\" noOfFrames=2 } spriteType={ name=\"GFX_zz_bad\" noOfFrames=-1 } }\n"),
                ("common/ideologies/00_zz.txt", "ideologies = { zz_solar = { color = { 210 80 40 } } zz_lunar = { color = { 30 90 220 } } }\n"),
                ("common/bop/00_zz.txt", "zz_council_bop = { initial_value = 0.0 left_side = zz_left_guild right_side = zz_right_crown range = { id = zz_mid_range min = -0.2 max = 0.2 } side = { id = zz_left_guild range = { id = zz_left_range min = -1.2 max = -0.2 } } side = { id = zz_right_crown range = { id = zz_right_range min = 0.2 max = 1.0 } } }\n"),
            ],
        );
        let key = crate::SourceKey { source_id: "definitions-places-test".into(), revision: path.display().to_string() };
        let source = std::sync::Arc::new(crate::Source::open_choosing(key, path, &std::collections::BTreeMap::new(), &std::sync::atomic::AtomicBool::new(false)).unwrap());
        let defs = super::definitions(&source, Some(&options));

        let sea = defs.strategic_region(1).unwrap().unwrap();
        assert_eq!(sea.name_key, "ZZ_SEA_ONE");
        assert_eq!(sea.sea, Ok(true));
        assert_eq!(sea.naval_terrain.as_deref(), Some("zz_shoals"));
        let land = defs.strategic_region(2).unwrap().unwrap();
        assert_eq!(land.name_key, "ZZ_LAND_TWO");
        assert_eq!(land.sea, Ok(false));
        assert_eq!(land.naval_terrain, None);
        assert_eq!(defs.strategic_region(99).unwrap(), None);

        assert_eq!(defs.terrain("zz_shoals").unwrap().map(|t| t.minimum_seazone_dominance), Some(6_100_000));
        assert_eq!(defs.naval_terrain_minimum(sea.naval_terrain.as_deref()), Ok(6_100_000));
        assert_eq!(defs.naval_terrain_minimum(None), Ok(13_700_000));
        assert_eq!(defs.terrain("zz_absent").unwrap(), None);

        let st = defs.state(10).unwrap().unwrap();
        assert_eq!(st.name_key, Ok("ZZ_STATE_TEN".to_owned()));
        assert_eq!(defs.state(99).unwrap(), None);

        let rail = defs.building("rail_way").unwrap().unwrap();
        assert_eq!((rail.name_key.as_str(), rail.icon_frame, rail.special_icon.as_deref()), ("rail_way", Some(6), None));
        assert_eq!(defs.building("zz_absent").unwrap(), None);
        let rocket = defs.rocket_building().unwrap().unwrap();
        assert_eq!((rocket.name_key.as_str(), rocket.icon_frame, rocket.special_icon.as_deref()), ("zz_rocket_pad", Some(3), Some("GFX_zz_rocket")));

        assert_eq!(defs.define_fixed5("NNavy", "DOMINANCE_CONTROLLED_THRESHOLD_RATIO"), Ok(73_000));
        assert_eq!(defs.define_i32("NOperatives", "OPERATIVE_CAPTURE_DURATION_IN_DAYS"), Ok(47));
        assert!(defs.define_i32("NOperatives", "ZZ_ABSENT_DEFINE").is_err(), "a missing define must be an error, never a default zero");
        assert!(defs.define_fixed5("NNavy", "ZZ_ABSENT_DEFINE").is_err());

        assert_eq!(defs.leader_trait(0).unwrap(), None);
        assert_eq!(defs.leader_trait(1).unwrap().map(|t| t.token), Some("zz_sharp_eye".to_owned()));
        assert_eq!(defs.leader_skill_cost(1, 3), Ok(Some(250)));
        assert_eq!(defs.leader_skill_cost(2, 3), Ok(None));
        assert_eq!(defs.operation("zz_op_heist").unwrap().map(|op| op.name_key), Some("ZZ_OP_HEIST_NAME".to_owned()));

        let sprite = defs.sprite("GFX_KQA_ace_Vex_Tarn").unwrap().unwrap();
        assert_eq!((sprite.texture.as_deref(), sprite.frames), (Some("gfx/aces/vex.dds"), 2));
        assert_eq!(defs.sprite("GFX_zz_absent").unwrap(), None);
        assert!(defs.sprite("GFX_zz_bad").is_err());

        let solar = defs.ideology("zz_solar").unwrap().unwrap();
        assert_eq!((solar.name_key.as_str(), solar.color, solar.order), ("zz_solar", Ok([210, 80, 40]), 0));
        let lunar = defs.ideology("ZZ_LUNAR").unwrap().unwrap();
        assert_eq!((lunar.name_key.as_str(), lunar.color, lunar.order), ("zz_lunar", Ok([30, 90, 220]), 1));
        assert_eq!(defs.ideology("zz_absent").unwrap(), None);

        let bop = defs.power_balance("zz_council_bop").unwrap().unwrap();
        assert_eq!((bop.left.as_deref(), bop.right.as_deref()), (Some("zz_left_guild"), Some("zz_right_crown")));
        assert_eq!(
            bop.ranges,
            vec![
                dataset::definitions::PowerBalanceRange { id: "zz_mid_range".to_owned(), min: -20_000, max: 20_000 },
                dataset::definitions::PowerBalanceRange { id: "zz_left_range".to_owned(), min: -120_000, max: -20_000 },
                dataset::definitions::PowerBalanceRange { id: "zz_right_range".to_owned(), min: 20_000, max: 100_000 },
            ]
        );
        assert_eq!(defs.power_balance("zz_absent").unwrap(), None);

        drop(source);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn recorded_sub_unit_icon_gui_name_rule_and_goal_icon_definitions_are_read_from_the_recordings_own_content() {
        crate::test_fixtures::game::enter();
        let root = std::env::temp_dir().join(format!("bp-defs-n4-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (path, options) = crate::test_fixtures::recording_with_facts(
            &root,
            &[
                ("common/defines/zz.lua", "NDefines={NGame={MAX_SCRIPTED_LOC_RECURSION=23},NCharacter={OFFICER_CORP_ADVISOR_ENTRIES_IN_MENU={}}}"),
                (
                    "common/units/equipment/00_zz.txt",
                    "equipments = {\n\
                        zz_pike_eq = { is_archetype = yes type = infantry }\n\
                        zz_pike_eq_0 = { archetype = zz_pike_eq }\n\
                        zz_glider_eq = { is_archetype = yes type = fighter }\n\
                        zz_glider_eq_1 = { archetype = zz_glider_eq }\n\
                        zz_blimp_eq = { is_archetype = yes type = tactical_bomber }\n\
                        zz_blimp_eq_1 = { archetype = zz_blimp_eq }\n\
                        zz_lantern_eq = { is_archetype = yes type = infantry }\n\
                        zz_lantern_eq_0 = { archetype = zz_lantern_eq }\n\
                    }\n",
                ),
                (
                    "common/units/00_zz.txt",
                    "sub_units = {\n\
                        zz_pikemen = { group = zz_line type = { infantry } need = { zz_pike_eq_0 = 80 } }\n\
                        zz_skiff = { type = { screen_ship } }\n\
                        zz_barge = { type = { capital_ship } }\n\
                        zz_wing_glider = { type = { fighter } need = { zz_glider_eq_1 = 1 } }\n\
                        zz_wing_blimp = { type = { tactical_bomber } need = { zz_blimp_eq_1 = 1 } }\n\
                    }\n",
                ),
                (
                    "interface/zz_icons.gfx",
                    "spriteTypes = {\n\
                        spriteType = { name = \"GFX_KQA_zz_pike_eq_medium\" texturefile = \"gfx/zz/kqa_pike.dds\" }\n\
                        spriteType = { name = \"GFX_zz_pike_eq_medium\" texturefile = \"gfx/zz/pike.dds\" }\n\
                        spriteType = { name = \"GFX_zz_lantern_eq_0_medium\" texturefile = \"gfx/zz/lantern0.dds\" }\n\
                        spriteType = { name = \"GFX_zz_goal_banner\" texturefile = \"gfx/zz/banner.dds\" }\n\
                    }\n",
                ),
                (
                    "interface/zz_deploy.gui",
                    "guiTypes = { containerWindowType = { name = \"military_deployment_conveyor_view\"\n\
                        buttonType = { name = \"low_prio\" pdx_tooltip = \"ZZ_PRIO_LOW\" }\n\
                        buttonType = { name = \"medium_prio\" pdx_tooltip = \"ZZ_PRIO_MED\" }\n\
                        buttonType = { name = \"high_prio\" pdx_tooltip = \"ZZ_PRIO_HIGH\" }\n\
                        iconType = { name = \"zz_skill_bg\" spriteType = \"GFX_zz_skill\" }\n\
                    } }\n",
                ),
                ("common/idea_tags/zz.txt", "idea_categories = { zz_cabinet = { slot = zz_minister } }"),
                ("common/ideas/zz.txt", "ideas = { zz_minister = { zz_charter_idea = { } zz_unnamed_counsel = { } } }"),
                ("common/names/00_zz.txt", "default = { male = { names = { \"Tarin\" } surnames = { \"Vex\" } } }"),
                ("common/unit_leader/00_zz.txt", "leader_traits = { zz_keen_eye = { type = land cost = 500 } }"),
                ("common/wargoals/zz.txt", "wargoal_types = { zz_claim = { war_name = ZZ_CLAIM_WAR } }"),
                ("common/decisions/categories/zz.txt", "ZZ_ACTS = { }"),
                ("common/decisions/zz.txt", "ZZ_ACTS = { zz_muster_act = { allowed = { always = yes } } }"),
                (
                    "common/factions/goals/zz.txt",
                    "zz_banner_goal = { name = ZZ_GOAL_ONE group = zz_goal_banner }\n\
                     zz_missing_sprite_goal = { name = ZZ_GOAL_TWO group = zz_goal_ghost }\n\
                     zz_groupless_goal = { name = ZZ_GOAL_THREE }\n",
                ),
                (
                    "localisation/english/zz_l_english.yml",
                    "\u{feff}l_english:\n\
                     POLITICS_ADVISOR_NAME_PATTERN:0 \"$NAME$ $SURNAME$\"\n\
                     KQA_zz_charter_idea:0 \"Korr Charter\"\n\
                     zz_charter_idea:0 \"Plain Charter\"\n\
                     KQA_zz_keen_eye:0 \"Korr Keen Eye\"\n\
                     zz_keen_eye:0 \"Keen Eye\"\n\
                     KQA_COS_zz_muster_act_zz_solar:0 \"Solar Cosmetic Muster\"\n\
                     KQA_zz_muster_act:0 \"Korr Muster\"\n\
                     zz_muster_act:0 \"Plain Muster\"\n\
                     KQA_ADJ:0 \"Korran\"\n\
                     KQA_zz_solar_ADJ:0 \"Solar Korran\"\n",
                ),
            ],
        );
        let key = crate::SourceKey { source_id: "definitions-n4-test".into(), revision: path.display().to_string() };
        let source = std::sync::Arc::new(crate::Source::open_choosing(key, path, &std::collections::BTreeMap::new(), &std::sync::atomic::AtomicBool::new(false)).unwrap());
        let defs = super::definitions(&source, Some(&options));

        let look = |group: Option<&[u8]>| dataset::definitions::NamingLook { tag: "KQA".into(), ruling_group: group.map(<[u8]>::to_vec), ..Default::default() };
        assert_eq!(defs.country_name_with(&[look(None)], "_ADJ").as_deref(), Ok("Korran"));
        assert_eq!(defs.country_name_with(&[look(Some(b"zz_solar"))], "_ADJ").as_deref(), Ok("Solar Korran"), "the ruling group's adjective comes first");
        assert!(defs.country_name_with(&[], "_ADJ").is_err());
        assert_eq!(defs.war_goal_name_prefix("zz_claim").as_deref(), Ok("ZZ_CLAIM_WAR"));
        assert!(defs.war_goal_name_prefix("zz_absent").unwrap_err().contains("absent"));
        let pike = defs.sub_unit("zz_pikemen").unwrap().unwrap();
        assert_eq!(pike.group.as_deref(), Some("zz_line"));
        assert_eq!(pike.order, 0);
        assert_eq!(pike.naval, Ok(false));
        assert_eq!(pike.naval_order, None);
        assert_eq!(pike.requirements, vec![("zz_pike_eq".to_owned(), 8_000_000)]);
        let skiff = defs.sub_unit("zz_skiff").unwrap().unwrap();
        let barge = defs.sub_unit("zz_barge").unwrap().unwrap();
        assert_eq!((skiff.naval, skiff.naval_order), (Ok(true), Some(0)));
        assert_eq!((barge.naval, barge.naval_order), (Ok(true), Some(1)));
        assert_eq!(defs.sub_unit("zz_absent").unwrap(), None);

        assert_eq!(defs.equipment_archetype("zz_pike_eq_0").unwrap().as_deref(), Some("zz_pike_eq"));
        assert_eq!(defs.equipment_archetype("zz_absent").unwrap(), None);

        assert_eq!(defs.air_archetype_order("zz_glider_eq").unwrap(), Some(0));
        assert_eq!(defs.air_archetype_order("zz_blimp_eq").unwrap(), Some(1));
        assert_eq!(defs.air_archetype_order("zz_absent").unwrap(), None);

        assert_eq!(defs.equipment_type_icon("zz_pike_eq", Some("KQA")).unwrap().as_deref(), Some("GFX_KQA_zz_pike_eq_medium"));
        assert_eq!(defs.equipment_type_icon("zz_pike_eq", Some("ZZB")).unwrap().as_deref(), Some("GFX_zz_pike_eq_medium"));
        assert_eq!(defs.equipment_type_icon("zz_lantern_eq", Some("KQA")).unwrap().as_deref(), Some("GFX_zz_lantern_eq_0_medium"));
        assert_eq!(defs.equipment_type_icon("zz_blimp_eq", Some("KQA")).unwrap(), None);

        assert_eq!(defs.gui_button_tooltip("military_deployment_conveyor_view", "low_prio").unwrap().as_deref(), Some("ZZ_PRIO_LOW"));
        assert_eq!(defs.gui_button_tooltip("military_deployment_conveyor_view", "high_prio").unwrap().as_deref(), Some("ZZ_PRIO_HIGH"));
        assert!(defs.gui_button_tooltip("military_deployment_conveyor_view", "zz_no_button").is_err());
        assert_eq!(defs.gui_icon_sprite("military_deployment_conveyor_view", "zz_skill_bg").unwrap().as_deref(), Some("GFX_zz_skill"));
        assert!(defs.gui_icon_sprite("military_deployment_conveyor_view", "zz_no_icon").is_err());

        let query = |token, tag| dataset::definitions::IdeaNameQuery {
            token,
            tag,
            slot: 2,
            cosmetic_tag: "",
            name_tag: "",
            original_or_own_tag: tag,
            civil_war: None,
        };
        assert_eq!(defs.idea_name(query("zz_charter_idea", "KQA")).unwrap(), Some(dataset::definitions::IdeaName::Key("KQA_zz_charter_idea".to_owned())));
        assert_eq!(defs.idea_name(query("zz_charter_idea", "ZZB")).unwrap(), Some(dataset::definitions::IdeaName::Key("zz_charter_idea".to_owned())));
        assert_eq!(defs.idea_name(query("zz_unnamed_counsel", "KQA")).unwrap(), Some(dataset::definitions::IdeaName::Generated("Tarin Vex".to_owned())));
        assert_eq!(defs.idea_name(query("zz_absent", "KQA")).unwrap(), None);

        assert_eq!(defs.leader_trait_name_key("zz_keen_eye", "KQA").unwrap().as_deref(), Some("KQA_zz_keen_eye"));
        assert_eq!(defs.leader_trait_name_key("zz_keen_eye", "ZZB").unwrap().as_deref(), Some("zz_keen_eye"));
        assert_eq!(defs.leader_trait_name_key("zz_absent", "KQA").unwrap(), None);
        assert_eq!(defs.leader_trait_required("zz_keen_eye").unwrap(), Some(500));
        assert_eq!(defs.leader_trait_required("zz_absent").unwrap(), None);

        assert_eq!(defs.decision_name_key("zz_muster_act", "KQA", "KQA_COS", "zz_solar").unwrap().as_deref(), Some("KQA_COS_zz_muster_act_zz_solar"));
        assert_eq!(defs.decision_name_key("zz_muster_act", "KQA", "", "zz_lunar").unwrap().as_deref(), Some("KQA_zz_muster_act"));
        assert_eq!(defs.decision_name_key("zz_muster_act", "ZZB", "", "").unwrap().as_deref(), Some("zz_muster_act"));
        assert_eq!(defs.decision_name_key("zz_absent", "KQA", "", "").unwrap(), None);

        assert_eq!(defs.faction_goal_icon("zz_banner_goal").unwrap().as_deref(), Some("GFX_zz_goal_banner"));
        assert!(defs.faction_goal_icon("zz_missing_sprite_goal").is_err());
        assert!(defs.faction_goal_icon("zz_groupless_goal").is_err());
        assert_eq!(defs.faction_goal_icon("zz_absent").unwrap(), None);

        drop(source);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn recorded_event_and_decision_icon_definitions_are_read_from_the_recordings_own_content() {
        crate::test_fixtures::game::enter();
        let root = std::env::temp_dir().join(format!("bp-defs-k3-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (path, options) = crate::test_fixtures::recording_with_facts(
            &root,
            &[
                ("common/defines/zz.lua", "NDefines={NGame={MAX_SCRIPTED_LOC_RECURSION=23},NCharacter={OFFICER_CORP_ADVISOR_ENTRIES_IN_MENU={}}}"),
                (
                    "events/00_zz_events.txt",
                    "add_namespace = zz_ev\n\
                     country_event = {\n\
                         id = zz_ev.1\n\
                         title = zz_ev.1.t\n\
                         desc = zz_ev.1.d\n\
                         picture = GFX_zz_ev_flood\n\
                         option = { name = zz_ev.1.a }\n\
                         option = { name = zz_ev.1.b }\n\
                     }\n\
                     news_event = {\n\
                         id = zz_ev.2\n\
                         title = { text = zz_ev.2.t1 }\n\
                         title = { text = zz_ev.2.t2 }\n\
                         desc = zz_ev.2.d\n\
                         picture = GFX_zz_ev_undeclared\n\
                         option = { }\n\
                     }\n",
                ),
                ("common/decisions/categories/zz.txt", "ZZ_WORKS = { }"),
                (
                    "common/decisions/zz.txt",
                    "ZZ_WORKS = {\n\
                         zz_dec_named = { icon = generic_ignored }\n\
                         zz_dec_authored = { icon = zz_hammer }\n\
                         zz_dec_triggered_direct = { icon = { key = zz_a } icon = { key = zz_b } }\n\
                         zz_dec_triggered_ambiguous = { icon = { key = zz_a } icon = { key = zz_b } }\n\
                         zz_dec_fallback = { }\n\
                     }\n",
                ),
                (
                    "interface/zz_k3.gfx",
                    "spriteTypes = {\n\
                         spriteType = { name = \"GFX_zz_ev_flood\" texturefile = \"gfx/zz/flood.dds\" }\n\
                         spriteType = { name = \"GFX_decision_zz_dec_named\" texturefile = \"gfx/zz/named.dds\" }\n\
                         spriteType = { name = \"GFX_decision_zz_hammer\" texturefile = \"gfx/zz/hammer.dds\" }\n\
                         spriteType = { name = \"GFX_decision_zz_dec_triggered_direct\" texturefile = \"gfx/zz/direct.dds\" }\n\
                         spriteType = { name = \"GFX_decision_unknown\" texturefile = \"gfx/zz/unknown.dds\" }\n\
                     }\n",
                ),
            ],
        );
        let key = crate::SourceKey { source_id: "definitions-k3-test".into(), revision: path.display().to_string() };
        let source = std::sync::Arc::new(crate::Source::open_choosing(key, path, &std::collections::BTreeMap::new(), &std::sync::atomic::AtomicBool::new(false)).unwrap());
        let defs = super::definitions(&source, Some(&options));

        let ev1 = defs.event("zz_ev.1").unwrap().unwrap();
        assert_eq!(ev1.title_key, Ok(Some("zz_ev.1.t".to_owned())));
        assert_eq!(ev1.description_key, Ok(Some("zz_ev.1.d".to_owned())));
        assert_eq!(ev1.picture, Ok(Some("GFX_zz_ev_flood".to_owned())));
        assert_eq!(ev1.option_keys, vec![Ok(Some("zz_ev.1.a".to_owned())), Ok(Some("zz_ev.1.b".to_owned()))]);

        let ev2 = defs.event("zz_ev.2").unwrap().unwrap();
        assert!(ev2.title_key.is_err(), "differing title candidates must be refused by name");
        assert_eq!(ev2.description_key, Ok(Some("zz_ev.2.d".to_owned())));
        assert!(ev2.picture.unwrap_err().contains("undeclared"));
        assert_eq!(ev2.option_keys, vec![Ok(None)]);

        assert!(defs.event("zz_ev.99").is_err(), "absent event id is refused by name");
        assert!(defs.event("zz_unknown.1").is_err(), "unregistered namespace is refused by name");

        assert_eq!(defs.decision_icon("zz_dec_named").unwrap().as_deref(), Some("GFX_decision_zz_dec_named"));
        assert_eq!(defs.decision_icon("zz_dec_authored").unwrap().as_deref(), Some("GFX_decision_zz_hammer"));
        assert_eq!(defs.decision_icon("zz_dec_triggered_direct").unwrap().as_deref(), Some("GFX_decision_zz_dec_triggered_direct"));
        assert!(defs.decision_icon("zz_dec_triggered_ambiguous").unwrap_err().contains("triggers"));
        assert_eq!(defs.decision_icon("zz_dec_fallback").unwrap().as_deref(), Some("GFX_decision_unknown"));
        assert_eq!(defs.decision_icon("zz_dec_absent").unwrap(), None);

        drop(source);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn recorded_names_fill_a_template_through_the_recorded_formatter() {
        use dataset::{Arg, NameSource};
        let localisation: content_reader_localisation::localisation::Localisation = [
            ("ZZ_HELD_BY".to_owned(), "Held by $WHO$".to_owned()),
            ("ZZ_COUNTED".to_owned(), "$NUM$ quills".to_owned()),
            ("ZZ_SCRIPTED".to_owned(), "[Root.GetName] quills".to_owned()),
        ]
        .into_iter()
        .collect();
        let names = super::RecordedNames(std::sync::Arc::new(localisation));
        assert_eq!(names.format("ZZ_HELD_BY", &[("WHO", Arg::Text("Quorl"))]), Ok(Some("Held by Quorl".to_owned())));
        assert_eq!(names.format("ZZ_COUNTED", &[("NUM", Arg::Int(7))]), Ok(Some("7 quills".to_owned())));
        assert_eq!(names.format("ZZ_ABSENT", &[("WHO", Arg::Text("Quorl"))]), Ok(None));
        let scripted = names.format("ZZ_SCRIPTED", &[]).unwrap_err();
        assert!(scripted.contains("[Root.GetName]"), "a scripted expression is refused by name: {scripted}");
    }

    #[test]
    fn warm_checked_surfaces_content_load_failures() {
        let root = std::env::temp_dir().join(format!("warm-checked-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let (source, context) = crate::test_fixtures::source_with_content(
            vec![crate::test_fixtures::source(1, 0, Some(1))],
            &root,
        );
        let mut bad = context.content.unwrap();
        bad.allow_unverified = false;
        let err = source
            .in_scope(|| super::warm_checked(&source, &bad))
            .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("unverified content"), "{err}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn localisation_for_shares_cached_arc_with_localisation() {
        let root = std::env::temp_dir().join(format!("shared-loc-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let (source, context) = crate::test_fixtures::source_with_content(
            vec![crate::test_fixtures::source(1, 0, Some(1))],
            &root,
        );
        let content = context.content.unwrap();
        let resolved = source.content(&content.options).unwrap();
        let first = super::localisation(&source, &content).unwrap();
        let second = super::localisation_for(
            &source,
            &content.options,
            content.allow_unverified,
            &resolved,
        )
        .unwrap();
        assert!(std::sync::Arc::ptr_eq(&first, &second));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn recorded_division_name_group_medal_and_fixed5_array_definitions_are_read_from_the_recordings_own_content() {
        crate::test_fixtures::game::enter();
        let root = std::env::temp_dir().join(format!("bp-defs-k12-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (path, options) = crate::test_fixtures::recording_with_facts(
            &root,
            &[
                ("common/defines/zz.lua", "NDefines={NMilitary={UNIT_EXP_LEVELS={0.1,0.3,0.75,0.9}}}"),
                (
                    "common/units/names_divisions/00_zz.txt",
                    "ZZ_INF_GROUP = {\n\
                        name = \"Zed Foot\"\n\
                        fallback_name = \"%d. Zed Reserve\"\n\
                        ordered = {\n\
                            1 = { \"%d. Zed Guard\" }\n\
                            3 = { \"%s Zed Legion\" }\n\
                        }\n\
                        unordered = {\n\
                            0 = { \"Zed Free Band\" }\n\
                        }\n\
                    }\n",
                ),
                (
                    "common/unit_medals/00_zz.txt",
                    "unit_medals = {\n\
                        zz_iron_quill = { icon = GFX_zz_medal_strip frame = 3 }\n\
                        zz_plain_pin = { }\n\
                    }\n",
                ),
            ],
        );
        let key = crate::SourceKey { source_id: "definitions-k12-test".into(), revision: path.display().to_string() };
        let source = std::sync::Arc::new(crate::Source::open_choosing(key, path, &std::collections::BTreeMap::new(), &std::sync::atomic::AtomicBool::new(false)).unwrap());
        let defs = super::definitions(&source, Some(&options));

        assert_eq!(defs.division_name_group(b"ZZ_INF_GROUP", 1, true).as_deref(), Ok("1. Zed Guard"));
        assert_eq!(defs.division_name_group(b"ZZ_INF_GROUP", 3, true).as_deref(), Ok("III Zed Legion"));
        assert_eq!(defs.division_name_group(b"ZZ_INF_GROUP", 5, true).as_deref(), Ok("5. Zed Reserve"));
        assert_eq!(defs.division_name_group(b"ZZ_INF_GROUP", 0, false).as_deref(), Ok("Zed Free Band"));
        assert!(defs.division_name_group(b"ZZ_ABSENT_GROUP", 1, true).is_err());

        assert_eq!(
            defs.medal(1, "zz_iron_quill"),
            Ok(Some(dataset::definitions::Medal { icon: Some("GFX_zz_medal_strip".to_owned()), frame: 2 }))
        );
        assert_eq!(defs.medal(2, "zz_plain_pin"), Ok(Some(dataset::definitions::Medal { icon: None, frame: 0 })));
        assert_eq!(defs.medal(1, "zz_plain_pin"), Ok(None));
        assert_eq!(defs.medal(9, "zz_iron_quill"), Ok(None));

        assert_eq!(defs.define_fixed5_array("NMilitary", "UNIT_EXP_LEVELS"), Ok(vec![10_000, 30_000, 75_000, 90_000]));
        assert!(defs.define_fixed5_array("NMilitary", "ZZ_ABSENT_ARRAY").is_err());

        drop(source);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn recorded_focus_idea_category_icon_and_character_definitions_are_read_from_the_recordings_own_content() {
        crate::test_fixtures::game::enter();
        let root = std::env::temp_dir().join(format!("bp-defs-k10-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (path, options) = crate::test_fixtures::recording_with_facts(
            &root,
            &[
                (
                    "common/defines/zz.lua",
                    "NDefines={NGame={MAX_SCRIPTED_LOC_RECURSION=23},NFocus={FOCUS_POINT_DAYS=5},NCharacter={OFFICER_CORP_ADVISOR_ENTRIES_IN_MENU={}}}",
                ),
                (
                    "common/national_focus/zz.txt",
                    "focus_tree = {\n\
                        id = zz_tree\n\
                        focus = { id = zz_charter text = zz_charter_title cost = 5 icon = GFX_zz_charter }\n\
                        focus = { id = zz_override cost = 10 icon = GFX_zz_charter }\n\
                        focus = { id = zz_triggered cost = 2 icon = { GFX_zz_a = { always = yes } GFX_zz_b = yes } }\n\
                        focus = { id = zz_nocost icon = GFX_zz_charter }\n\
                    }\n",
                ),
                (
                    "common/continuous_focus/zz.txt",
                    "continuous_focus_palette = { id = zz_pal focus = { id = zz_cont text = zz_cont_title icon = GFX_zz_cont } }\n",
                ),
                (
                    "common/idea_tags/zz.txt",
                    "idea_categories = {\n\
                        zz_country = { type = national_spirit }\n\
                        zz_hidden = { hidden = yes slot = zz_secret }\n\
                        zz_laws = { slot = zz_economy }\n\
                        zz_staff = { character_slot = zz_advisor character_slot = zz_advisor }\n\
                    }\n",
                ),
                (
                    "common/ideas/zz.txt",
                    "ideas = {\n\
                        zz_country = { zz_rain_spirit = { name = zz_rain_title picture = zz_rain_pic } }\n\
                        zz_economy = { law = yes zz_open_ledger = { } }\n\
                    }\n",
                ),
                (
                    "common/characters/zz.txt",
                    "characters = {\n\
                        zz_char_kestrel = {\n\
                            name = ZZ_KESTREL_NAME\n\
                            portraits = { civilian = { small = \"GFX_zz_kestrel_small\" } }\n\
                            advisor = { slot = zz_advisor idea_token = zz_adv_kestrel }\n\
                        }\n\
                        zz_char_tex = {\n\
                            name = ZZ_TEX_NAME\n\
                            portraits = { army = { small = \"gfx/zz/tex_small.dds\" } }\n\
                            advisor = { slot = zz_advisor idea_token = zz_adv_tex }\n\
                        }\n\
                    }\n",
                ),
                (
                    "interface/zz_k10.gfx",
                    "spriteTypes = {\n\
                        spriteType = { name = \"GFX_zz_charter\" texturefile = \"gfx/zz/charter.dds\" }\n\
                        spriteType = { name = \"GFX_KRR_zz_override\" texturefile = \"gfx/zz/krr_override.dds\" }\n\
                        spriteType = { name = \"GFX_zz_cont\" texturefile = \"gfx/zz/cont.dds\" }\n\
                        spriteType = { name = \"GFX_idea_zz_rain_pic_KRR\" texturefile = \"gfx/zz/rain_krr.dds\" }\n\
                        spriteType = { name = \"GFX_idea_zz_rain_pic\" texturefile = \"gfx/zz/rain.dds\" }\n\
                        spriteType = { name = \"GFX_zz_kestrel_small\" texturefile = \"gfx/zz/kestrel.dds\" }\n\
                    }\n",
                ),
                (
                    "localisation/english/zz_l_english.yml",
                    "\u{feff}l_english:\n\
                     zz_rain_title_desc:0 \"Steady rain feeds the canal.\"\n",
                ),
            ],
        );
        let key = crate::SourceKey { source_id: "definitions-k10-test".into(), revision: path.display().to_string() };
        let source = std::sync::Arc::new(crate::Source::open_choosing(key, path, &std::collections::BTreeMap::new(), &std::sync::atomic::AtomicBool::new(false)).unwrap());
        let defs = super::definitions(&source, Some(&options));

        let charter = defs.focus_details("zz_charter", false, Some("KRR")).unwrap().unwrap();
        assert_eq!(charter.name_key, "zz_charter_title");
        assert_eq!(charter.duration_fixed5, Ok(Some(2_500_000)));
        assert_eq!(charter.icon, Ok(Some("GFX_zz_charter".to_owned())));

        let overridden = defs.focus_details("zz_override", false, Some("KRR")).unwrap().unwrap();
        assert_eq!(overridden.duration_fixed5, Ok(Some(5_000_000)));
        assert_eq!(overridden.icon, Ok(Some("GFX_KRR_zz_override".to_owned())));
        assert_eq!(defs.focus_details("zz_override", false, Some("MNN")).unwrap().unwrap().icon, Ok(Some("GFX_zz_charter".to_owned())));

        let triggered = defs.focus_details("zz_triggered", false, Some("KRR")).unwrap().unwrap();
        assert!(triggered.icon.unwrap_err().contains("triggers"));
        assert_eq!(defs.focus_details("zz_nocost", false, None).unwrap().unwrap().duration_fixed5, Ok(None));

        let cont = defs.focus_details("zz_cont", true, Some("KRR")).unwrap().unwrap();
        assert_eq!(cont.name_key, "zz_cont_title");
        assert_eq!(cont.duration_fixed5, Ok(None));
        assert_eq!(cont.icon, Ok(Some("GFX_zz_cont".to_owned())));
        assert_eq!(defs.focus_details("zz_cont", false, None).unwrap(), None);

        let cats = defs.idea_categories().unwrap();
        assert_eq!(cats.gap, None);
        assert_eq!(cats.categories.len(), 4);
        let spirit_cat = defs.idea_category_info("zz_country").unwrap().unwrap();
        assert_eq!(spirit_cat.kind.as_deref(), Some("national_spirit"));
        let staff_cat = defs.idea_category_info("zz_advisor").unwrap().unwrap();
        assert_eq!(staff_cat.token, "zz_staff");
        assert_eq!(staff_cat.slots, vec![dataset::definitions::IdeaSlot { token: "zz_advisor".to_owned(), character: true, seats: 2 }]);

        assert_eq!(
            defs.idea_icon("zz_rain_spirit", None, Some("KRR")).unwrap(),
            Some(dataset::definitions::IconAsset::Sprite("GFX_idea_zz_rain_pic".to_owned()))
        );
        assert_eq!(defs.idea_description_key("zz_rain_spirit").unwrap().as_deref(), Some("zz_rain_title_desc"));
        assert_eq!(defs.idea_description_key("zz_open_ledger").unwrap(), None);

        let kestrel = defs.character_info("zz_char_kestrel").unwrap().unwrap();
        assert_eq!(kestrel.name_key, Ok(Some("ZZ_KESTREL_NAME".to_owned())));
        assert_eq!(kestrel.small_portrait, Ok(Some(dataset::definitions::IconAsset::Sprite("GFX_zz_kestrel_small".to_owned()))));
        assert_eq!(
            defs.idea_icon("zz_adv_kestrel", Some("zz_char_kestrel"), Some("KRR")).unwrap(),
            Some(dataset::definitions::IconAsset::Sprite("GFX_zz_kestrel_small".to_owned()))
        );
        let tex = defs.character_info("zz_char_tex").unwrap().unwrap();
        assert_eq!(tex.small_portrait, Ok(Some(dataset::definitions::IconAsset::Texture("gfx/zz/tex_small.dds".to_owned()))));
        assert_eq!(
            defs.advisor_character("zz_adv_kestrel").unwrap(),
            Some(dataset::definitions::AdvisorRole { character: "zz_char_kestrel".to_owned(), slot: "zz_advisor".to_owned() })
        );

        drop(source);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn recorded_province_region_and_state_definitions_are_read_from_the_recordings_own_content() {
        crate::test_fixtures::game::enter();
        let root = std::env::temp_dir().join(format!("bp-defs-k15-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (path, options) = crate::test_fixtures::recording_with_facts(
            &root,
            &[
                ("common/defines/zz.lua", "NDefines={NBuildings={MAX_BUILDING_LEVELS=19}}"),
                ("map/default.map", "definitions = \"definition.csv\"\nprovinces = \"provinces.bmp\"\nterrain = \"terrain.bmp\"\nrivers = \"rivers.bmp\"\nheightmap = \"heightmap.bmp\"\ntree_definition = \"trees.bmp\"\n"),
                ("map/definition.csv", "0;0;0;0;land;false;unknown;0\n1;10;0;0;sea;false;ocean;0\n2;20;0;0;land;true;plains;1\n3;30;0;0;sea;false;ocean;0\n4;40;0;0;land;false;plains;1\n"),
                (
                    "map/strategicregions/01_zz.txt",
                    "strategic_region={ id=1 name=\"ZZ_SEA_ONE\" provinces={ 1 3 } }\n\
                     strategic_region={ id=2 name=\"ZZ_LAND_TWO\" provinces={ 2 3 } }\n",
                ),
                ("history/states/10-zz.txt", "state={ id=10 name=\"ZZ_STATE_TEN\" provinces={ 2 } }\n"),
                (
                    "localisation/english/zz_l_english.yml",
                    "\u{feff}l_english:\n\
                     ZZ_SEA_ONE:0 \"Solvik Sound\"\n\
                     ZZ_STATE_TEN:0 \"Zed Valley\"\n\
                     KQA_VICTORY_POINTS_2:0 \"Korr Citadel\"\n\
                     VICTORY_POINTS_2:0 \"Plain Citadel\"\n",
                ),
            ],
        );
        let key = crate::SourceKey { source_id: "definitions-k15-test".into(), revision: path.display().to_string() };
        let source = std::sync::Arc::new(crate::Source::open_choosing(key, path, &std::collections::BTreeMap::new(), &std::sync::atomic::AtomicBool::new(false)).unwrap());
        let defs = super::definitions(&source, Some(&options));
        let names = super::names(&source, Some(&options));

        assert_eq!(defs.province_strategic_region(1), Ok(Some(1)));
        assert_eq!(defs.province_strategic_region(2), Ok(Some(2)));
        assert!(defs.province_strategic_region(3).unwrap_err().contains("multiple content strategic regions"));
        assert_eq!(defs.province_strategic_region(4), Ok(None));

        assert_eq!(defs.province_state(2), Ok(Some(10)));
        assert_eq!(defs.province_state(1), Ok(None));
        assert_eq!(defs.province_state(4), Ok(None));

        assert_eq!(dataset::definitions::sea_zone_name(1, &names, &defs).text().map(|t| t.as_str()), Some("Solvik Sound"));
        assert!(matches!(
            dataset::definitions::sea_zone_name(3, &names, &defs),
            widget_core::TextValue::Partial { text, reason, .. } if text.as_str() == "Sea zone 3" && reason.as_str().contains("multiple")
        ));
        assert_eq!(
            dataset::definitions::province_name(dataset::definitions::ProvinceNameQuery { province: 2, vp_tag: Some("KQA"), ..Default::default() }, &names, &defs)
                .text()
                .map(|t| t.as_str()),
            Some("Korr Citadel")
        );
        assert_eq!(
            dataset::definitions::province_name(dataset::definitions::ProvinceNameQuery { province: 1, ..Default::default() }, &names, &defs)
                .text()
                .map(|t| t.as_str()),
            Some("Solvik Sound")
        );

        drop(source);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn recorded_research_doctrine_and_special_project_definitions_are_read_from_the_recordings_own_content() {
        crate::test_fixtures::game::enter();
        let root = std::env::temp_dir().join(format!("bp-defs-k18a-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (path, options) = crate::test_fixtures::recording_with_facts(
            &root,
            &[
                (
                    "common/defines/zz_k18.lua",
                    "NDefines={NGame={MAX_SCRIPTED_LOC_RECURSION=23},NDoctrines={DEFAULT_REWARD_MASTERY=37.5}}",
                ),
                (
                    "common/terrain/zz_terrain.txt",
                    "categories = {\n\
                        zz_flat = { }\n\
                    }\n",
                ),
                (
                    "common/technology_tags/zz_tags.txt",
                    "technology_folders = {\n\
                        zz_optics_folder = { ledger = civilian }\n\
                        zz_hidden_folder = { available = { always = no } }\n\
                    }\n",
                ),
                (
                    "common/units/equipment/zz_eq.txt",
                    "equipments = {\n\
                        zz_prism_eq = { is_archetype = yes type = infantry }\n\
                        zz_prism_eq_1 = { archetype = zz_prism_eq }\n\
                    }\n",
                ),
                (
                    "common/technologies/zz_tech.txt",
                    "technologies = {\n\
                        zz_optic_relay = {\n\
                            folder = { name = zz_optics_folder position = { x = 0 y = 0 } }\n\
                        }\n\
                        zz_prism_tech = {\n\
                            enable_equipments = { zz_prism_eq_1 }\n\
                            folder = { name = zz_hidden_folder position = { x = 0 y = 0 } }\n\
                            folder = { name = zz_optics_folder position = { x = 1 y = 0 } }\n\
                        }\n\
                    }\n",
                ),
                (
                    "common/doctrines/folders/zz.txt",
                    "zz_land_folder = { name = ZZ_LAND_FOLDER_NAME tab_gfx = GFX_zz_land_tab }\n",
                ),
                (
                    "common/doctrines/tracks/zz.txt",
                    "zz_flank_track = { name = ZZ_FLANK_TRACK_NAME icon = GFX_zz_flank_track }\n",
                ),
                (
                    "common/doctrines/grand_doctrines/zz.txt",
                    "zz_grand_spear = {\n\
                        name = ZZ_GRAND_SPEAR_NAME\n\
                        icon = GFX_zz_grand_spear\n\
                        folder = zz_land_folder\n\
                        tracks = { zz_flank_track }\n\
                    }\n",
                ),
                (
                    "common/doctrines/subdoctrines/zz.txt",
                    "zz_sub_flank = {\n\
                        name = ZZ_SUB_FLANK_NAME\n\
                        icon = GFX_zz_sub_flank\n\
                        track = zz_flank_track\n\
                        rewards = {\n\
                            zz_step_one = { }\n\
                            zz_step_two = { mastery = 150 }\n\
                        }\n\
                    }\n",
                ),
                (
                    "common/special_projects/specialization/zz_spec.txt",
                    "zz_spec_optics = { }\n",
                ),
                (
                    "common/special_projects/projects/zz_proj.txt",
                    "zz_sp_prism = {\n\
                        specialization = zz_spec_optics\n\
                        narrative = { name = ZZ_SP_PRISM_TITLE }\n\
                        icon = GFX_zz_sp_custom\n\
                    }\n\
                    zz_sp_turbine = {\n\
                        specialization = zz_spec_optics\n\
                    }\n\
                    zz_sp_bad_spec = {\n\
                        specialization = zz_spec_missing\n\
                    }\n",
                ),
                (
                    "interface/zz_k18.gfx",
                    "spriteTypes = {\n\
                        spriteType = { name = \"GFX_zz_optic_relay_medium\" texturefile = \"gfx/zz/optic.dds\" }\n\
                        spriteType = { name = \"GFX_zz_land_tab\" texturefile = \"gfx/zz/land_tab.dds\" }\n\
                        spriteType = { name = \"GFX_zz_grand_spear\" texturefile = \"gfx/zz/grand.dds\" }\n\
                        spriteType = { name = \"GFX_zz_sub_flank\" texturefile = \"gfx/zz/sub.dds\" }\n\
                        spriteType = { name = \"GFX_zz_sp_custom\" texturefile = \"gfx/zz/sp_custom.dds\" }\n\
                        spriteType = { name = \"GFX_KRR_zz_sp_turbine\" texturefile = \"gfx/zz/krr_turbine.dds\" }\n\
                        spriteType = { name = \"GFX_PLACEHOLDER_sp_project_icon\" texturefile = \"gfx/zz/sp_ph.dds\" }\n\
                    }\n",
                ),
                (
                    "localisation/english/zz_k18_l_english.yml",
                    "\u{feff}l_english:\n\
                     KRR_ZZ_SP_PRISM_TITLE:0 \"Kestrel Prism Array\"\n\
                     ZZ_SP_PRISM_TITLE:0 \"Prism Array\"\n\
                     KRR_zz_spec_optics:0 \"Kestrel Optics\"\n\
                     zz_spec_optics:0 \"Optics Lab\"\n",
                ),
            ],
        );
        let key = crate::SourceKey { source_id: "definitions-k18a-test".into(), revision: path.display().to_string() };
        let source = std::sync::Arc::new(crate::Source::open_choosing(key, path, &std::collections::BTreeMap::new(), &std::sync::atomic::AtomicBool::new(false)).unwrap());
        let defs = super::definitions(&source, Some(&options));

        let folders = defs.research_folders().unwrap();
        assert_eq!(folders.len(), 2);
        assert_eq!(folders[0].key, "zz_optics_folder");
        assert_eq!(folders[0].available, Some(true));
        assert_eq!(folders[1].key, "zz_hidden_folder");
        assert_eq!(folders[1].available, Some(false));

        let relay = defs.technology_details("zz_optic_relay", None).unwrap().unwrap();
        assert_eq!(relay.name_key, Ok("zz_optic_relay".to_owned()));
        assert_eq!(relay.folder, Ok(Some("zz_optics_folder".to_owned())));
        assert_eq!(relay.icon, Ok(Some("GFX_zz_optic_relay_medium".to_owned())));

        let prism = defs.technology_details("zz_prism_tech", None).unwrap().unwrap();
        assert_eq!(prism.name_key, Ok("zz_prism_eq_1".to_owned()));
        assert_eq!(prism.folder, Ok(Some("zz_optics_folder".to_owned())));
        assert_eq!(prism.icon, Ok(None));

        assert_eq!(defs.doctrine_folders().unwrap(), vec!["zz_land_folder".to_owned()]);
        let df = defs.doctrine_folder("zz_land_folder").unwrap().unwrap();
        assert_eq!(df.name_key, Ok(Some("ZZ_LAND_FOLDER_NAME".to_owned())));
        assert_eq!(df.icon, Ok(Some("GFX_zz_land_tab".to_owned())));

        let grand = defs.doctrine_grand("zz_grand_spear").unwrap().unwrap();
        assert_eq!(grand.name_key, Ok(Some("ZZ_GRAND_SPEAR_NAME".to_owned())));
        assert_eq!(grand.icon, Ok(Some("GFX_zz_grand_spear".to_owned())));

        assert_eq!(defs.doctrine_track_name_key("zz_grand_spear", 0).unwrap().as_deref(), Some("ZZ_FLANK_TRACK_NAME"));
        assert_eq!(defs.doctrine_track_name_key("zz_grand_spear", 1).unwrap(), None);

        let sub = defs.doctrine_sub("zz_sub_flank").unwrap().unwrap();
        assert_eq!(sub.choice.name_key, Ok(Some("ZZ_SUB_FLANK_NAME".to_owned())));
        assert_eq!(sub.choice.icon, Ok(Some("GFX_zz_sub_flank".to_owned())));
        let rewards = sub.rewards.unwrap();
        assert_eq!(rewards.len(), 2);
        assert_eq!(rewards[0].name_key, "zz_sub_flank_zz_step_one");
        assert_eq!(rewards[0].threshold_fixed5, Ok(3_750_000));
        assert_eq!(rewards[1].name_key, "zz_sub_flank_zz_step_two");
        assert_eq!(rewards[1].threshold_fixed5, Ok(15_000_000));

        let sp_krr = defs.special_project("zz_sp_prism", Some("KRR")).unwrap().unwrap();
        assert_eq!(sp_krr.name_key, "KRR_ZZ_SP_PRISM_TITLE");
        assert_eq!(sp_krr.specialization_key, Ok(Some("KRR_zz_spec_optics".to_owned())));
        assert_eq!(sp_krr.icon, Ok(Some("GFX_zz_sp_custom".to_owned())));

        let sp_generic = defs.special_project("zz_sp_prism", Some("MNN")).unwrap().unwrap();
        assert_eq!(sp_generic.name_key, "ZZ_SP_PRISM_TITLE");
        assert_eq!(sp_generic.specialization_key, Ok(Some("zz_spec_optics".to_owned())));

        let sp_turbine = defs.special_project("zz_sp_turbine", Some("KRR")).unwrap().unwrap();
        assert_eq!(sp_turbine.icon, Ok(Some("GFX_KRR_zz_sp_turbine".to_owned())));
        let sp_turbine_other = defs.special_project("zz_sp_turbine", Some("MNN")).unwrap().unwrap();
        assert_eq!(sp_turbine_other.icon, Ok(Some("GFX_PLACEHOLDER_sp_project_icon".to_owned())));

        let sp_bad = defs.special_project("zz_sp_bad_spec", None).unwrap().unwrap();
        assert!(sp_bad.specialization_key.unwrap_err().contains("absent from content"));
        assert_eq!(defs.special_project("zz_sp_unknown", None).unwrap(), None);

        drop(source);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn recorded_faction_goal_and_upgrade_definitions_are_read_from_the_recordings_own_content() {
        crate::test_fixtures::game::enter();
        let root = std::env::temp_dir().join(format!("bp-defs-k18b-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (path, options) = crate::test_fixtures::recording_with_facts(
            &root,
            &[
                (
                    "common/factions/goals/zz_goals.txt",
                    "zz_goal_unity = {\n\
                        name = ZZ_GOAL_UNITY_NAME\n\
                        description = ZZ_GOAL_UNITY_DESC\n\
                        category = long_term\n\
                        group = FOCUS_FILTER_ZZ_UNITY\n\
                    }\n\
                    zz_goal_scripted = {\n\
                        name = ZZ_GOAL_SCRIPTED_NAME\n\
                        description = ZZ_GOAL_SCRIPTED_DESC\n\
                        category = short_term\n\
                    }\n",
                ),
                (
                    "common/factions/member_upgrades/zz_upg.txt",
                    "zz_upg_steel = { name = ZZ_UPG_STEEL_KEY bonus = 0.1 }\n\
                     zz_upg_bare = { bonus = 0.2 }\n",
                ),
                (
                    "common/factions/member_upgrades/member_groups/zz_groups.txt",
                    "zz_grp_armor = { name = ZZ_GRP_ARMOR_KEY upgrades = { zz_upg_steel } }\n\
                     zz_grp_unnamed = { upgrades = { zz_upg_bare } }\n",
                ),
                (
                    "interface/zz_k18b.gfx",
                    "spriteTypes = {\n\
                        spriteType = { name = \"GFX_FOCUS_FILTER_ZZ_UNITY\" texturefile = \"gfx/zz/unity.dds\" }\n\
                    }\n",
                ),
                (
                    "localisation/english/zz_k18b_l_english.yml",
                    "\u{feff}l_english:\n\
                     ZZ_GOAL_UNITY_NAME:0 \"Unity of the Pact\"\n\
                     ZZ_GOAL_UNITY_DESC:0 \"Stand together across every front.\"\n\
                     ZZ_GOAL_SCRIPTED_NAME:0 \"[Root.GetName] Pledge\"\n\
                     ZZ_GOAL_SCRIPTED_DESC:0 \"Dynamic [Root.GetAdjective] text\"\n\
                     LONG_TERM:0 \"Long Term\"\n\
                     SHORT_TERM:0 \"Short Term\"\n",
                ),
            ],
        );
        let key = crate::SourceKey { source_id: "definitions-k18b-test".into(), revision: path.display().to_string() };
        let source = std::sync::Arc::new(crate::Source::open_choosing(key, path, &std::collections::BTreeMap::new(), &std::sync::atomic::AtomicBool::new(false)).unwrap());
        let defs = super::definitions(&source, Some(&options));

        use dataset::definitions::DefinitionSource as _;
        let recorded = super::RecordedDefinitions::new(std::sync::Arc::clone(&source), options);
        let details = recorded.faction_goal_details("zz_goal_unity", &mut |_| Ok(None)).unwrap().unwrap();
        assert_eq!(details.name, Ok("Unity of the Pact".to_owned()));
        assert_eq!(details.description, Ok(Some("Stand together across every front.".to_owned())));
        assert_eq!(details.term.as_deref(), Some("long_term"));
        assert_eq!(details.term_name.as_deref(), Some("Long Term"));
        assert_eq!(defs.faction_goal_icon("zz_goal_unity").unwrap().as_deref(), Some("GFX_FOCUS_FILTER_ZZ_UNITY"));

        let scripted = recorded.faction_goal_details("zz_goal_scripted", &mut |_| Ok(None)).unwrap().unwrap();
        assert!(scripted.name.unwrap_err().contains("[Root.GetName]"));
        assert!(scripted.description.unwrap_err().contains("[Root.GetAdjective]"));
        assert_eq!(scripted.term_name.as_deref(), Some("Short Term"));

        assert_eq!(defs.faction_upgrade_name_key("zz_upg_steel").unwrap().as_deref(), Some("ZZ_UPG_STEEL_KEY"));
        assert_eq!(defs.faction_upgrade_name_key("zz_upg_bare").unwrap().as_deref(), Some("zz_upg_bare"));
        assert!(defs.faction_upgrade_name_key("zz_upg_missing").is_err());
        assert_eq!(defs.faction_upgrade_group_name_key("zz_grp_armor").unwrap().as_deref(), Some("ZZ_GRP_ARMOR_KEY"));
        assert!(defs.faction_upgrade_group_name_key("zz_grp_unnamed").unwrap_err().contains("authored name is unavailable"));

        drop(source);
        let _ = std::fs::remove_dir_all(&root);
    }
}

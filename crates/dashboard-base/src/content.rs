
use crate::{Source, products::ContentOptions};
use content_reader_localisation::localisation::{self, Localisation};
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
        let (localisation, diagnostics) = crate::catalogue::kept::kept_behind(
            crate::catalogue::kept::place::<Localisation>(source, &options.cache_dir, &[]),
            || content_reader_layers::content::diagnostics::capture(|| {
                localisation::read(layers, language).and_then(Localisation::packed)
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

pub fn names(source: &Source, content: Option<&ContentOptions>) -> dataset::Names {
    let Some(content) = content else {
        return dataset::Names::unavailable("The recording's content localisation was not opened for this bake");
    };
    match localisation(source, content) {
        Ok(localisation) => recording_facts::names::recorded(localisation),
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
    goals: Loaded<Arc<content_reader_politics::faction_goals::Catalog>>,
    catalogue: Loaded<Arc<crate::catalogue::Catalogue>>,
    research_folders: Loaded<Vec<dataset::definitions::ResearchFolder>>,
    icons: Loaded<Arc<crate::products::equipment_icon::IconContent>>,
    variant_icons: std::sync::Mutex<std::collections::HashMap<dataset::definitions::VariantIconQuery, Result<Option<dataset::definitions::Picture>, String>>>,
    decoded: recording_facts::definitions::Decoded,
}

fn loaded<T>(held: &Loaded<T>, load: impl FnOnce() -> Result<T, String>) -> Result<&T, String> {
    held.get_or_init(load).as_ref().map_err(Clone::clone)
}

impl RecordedDefinitions {
    fn new(source: Arc<Source>, options: ContentOptions) -> Self {
        Self {
            source,
            options,
            content: Default::default(),
            localisation: Default::default(),
            politics: Default::default(),
            goals: Default::default(),
            catalogue: Default::default(),
            research_folders: Default::default(),
            icons: Default::default(),
            variant_icons: Default::default(),
            decoded: Default::default(),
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

    fn goals(&self) -> Result<&Arc<content_reader_politics::faction_goals::Catalog>, String> {
        loaded(&self.goals, || content_reader_politics::faction_goals::cached(self.layers()?))
    }

    fn equipment(&self) -> Result<&Arc<content_reader_key_names::equipment::Database>, String> {
        self.decoded.equipment(self)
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
        self.decoded.bound(self, bound, token_of)
    }


    fn research_folders_decided(&self) -> Result<&Vec<dataset::definitions::ResearchFolder>, String> {
        loaded(&self.research_folders, || {
            let index = self.decoded.technologies(self)?;
            let world = self
                .catalogue()
                .ok()
                .and_then(|cat| cat.scripted_content().and_then(|c| c.unrecorded_trigger_world()).ok());
            Ok(index
                .folders
                .iter()
                .map(|folder| {
                    let available = match &folder.available {
                        None => Some(true),
                        Some(trigger) => world
                            .as_ref()
                            .and_then(|w| w.evaluate(trigger, crate::triggers::Scopes::empty()).decided().ok()),
                    };
                    dataset::definitions::ResearchFolder { key: folder.key.clone(), available }
                })
                .collect())
        })
    }

}

fn text_of(bytes: &[u8], what: &str) -> Result<String, String> {
    String::from_utf8(bytes.to_vec()).map_err(|_| format!("{what} is not UTF-8"))
}

impl recording_facts::definitions::Holder for RecordedDefinitions {
    fn layers(&self) -> Result<&content_reader_layers::ResolvedLayers, String> {
        RecordedDefinitions::layers(self)
    }

    fn tables(&self) -> Option<engine_executable::executable_tables::Tables> {
        self.source.tables()
    }

    fn localisation(&self) -> Result<&Localisation, String> {
        RecordedDefinitions::localisation(self)
    }

    fn politics(&self) -> Result<recording_facts::definitions::Politics<'_>, String> {
        let politics = RecordedDefinitions::politics(self)?;
        Ok(recording_facts::definitions::Politics { ideas: &politics.ideas, characters: &politics.characters, names: &politics.names })
    }

    fn events(&self) -> Result<&content_reader_events::events::LazyEvents, String> {
        Ok(self.catalogue()?.event_index())
    }

    fn refused(&self, why: &str, token: &str) {
        if let Ok(politics) = RecordedDefinitions::politics(self) {
            politics.catalogue.refuse(why, token);
        }
    }
}

impl dataset::definitions::DefinitionSource for RecordedDefinitions {
    fn idea(&self, token: &str) -> Result<Option<dataset::definitions::Idea>, String> {
        self.decoded.idea(self, token)
    }

    fn idea_category(&self, slot: &str) -> Result<Option<String>, String> {
        self.decoded.idea_category(self, slot)
    }

    fn decision(&self, token: &str) -> Result<Option<dataset::definitions::Decision>, String> {
        self.decoded.decision(self, token)
    }

    fn focus(&self, token: &str) -> Result<Option<dataset::definitions::Focus>, String> {
        self.decoded.focus(self, token)
    }

    fn faction_template(&self, template: &str, token_of: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<String>, String> {
        self.decoded.faction_template(self, template, token_of)
    }

    fn faction_goal(&self, goal: &str, token_of: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<dataset::definitions::Goal>, String> {
        self.decoded.faction_goal(self, goal, token_of)
    }

    fn leader_trait(&self, ordinal: u32) -> Result<Option<dataset::definitions::LeaderTrait>, String> {
        self.decoded.leader_trait(self, ordinal)
    }

    fn operation(&self, token: &str) -> Result<Option<dataset::definitions::Operation>, String> {
        self.decoded.operation(self, token)
    }

    fn strategic_region(&self, id: u32) -> Result<Option<dataset::definitions::StrategicRegion>, String> {
        self.decoded.strategic_region(self, id)
    }

    fn terrain(&self, name: &str) -> Result<Option<dataset::definitions::Terrain>, String> {
        self.decoded.terrain(self, name)
    }

    fn state(&self, id: u32) -> Result<Option<dataset::definitions::State>, String> {
        self.decoded.state(self, id)
    }

    fn building(&self, token: &str) -> Result<Option<dataset::definitions::Building>, String> {
        self.decoded.building(self, token)
    }

    fn factory_buildings(&self) -> Result<Vec<dataset::definitions::FactoryBuilding>, String> {
        self.decoded.factory_buildings(self)
    }

    fn define_fixed5(&self, section: &str, name: &str) -> Result<i64, String> {
        self.decoded.define_fixed5(self, section, name)
    }

    fn define_i32(&self, section: &str, name: &str) -> Result<i32, String> {
        self.decoded.define_i32(self, section, name)
    }

    fn leader_skill_cost(&self, skill: i32, category: i32) -> Result<Option<i32>, String> {
        self.decoded.leader_skill_cost(self, skill, category)
    }

    fn sprite(&self, name: &str) -> Result<Option<dataset::definitions::Sprite>, String> {
        self.decoded.sprite(self, name)
    }

    fn ideology(&self, token: &str) -> Result<Option<dataset::definitions::Ideology>, String> {
        self.decoded.ideology(self, token)
    }

    fn power_balance(&self, token: &str) -> Result<Option<dataset::definitions::PowerBalance>, String> {
        self.decoded.power_balance(self, token)
    }

    fn sub_unit(&self, token: &str) -> Result<Option<dataset::definitions::SubUnit>, String> {
        self.decoded.sub_unit(self, token)
    }

    fn equipment_archetype(&self, token: &str) -> Result<Option<String>, String> {
        self.decoded.equipment_archetype(self, token)
    }

    fn air_archetype_order(&self, archetype: &str) -> Result<Option<u32>, String> {
        self.decoded.air_archetype_order(self, archetype)
    }

    fn variant_icon(&self, query: &dataset::definitions::VariantIconQuery) -> Result<Option<dataset::definitions::Picture>, String> {
        if let Some(known) = self.variant_icons.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(query) {
            return known.clone();
        }
        let icons = self.icons()?;
        let shown = self.source.in_scope(|| crate::products::equipment_icon::query_icon(icons, query)).map(|icon| icon.map(dataset::definitions::Picture::from));
        self.variant_icons.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(query.clone(), shown.clone());
        shown
    }

    fn equipment_type_icon(&self, archetype: &str, tag: Option<&str>) -> Result<Option<String>, String> {
        self.decoded.equipment_type_icon(self, archetype, tag)
    }

    fn gui_button_tooltip(&self, window: &str, button: &str) -> Result<Option<String>, String> {
        self.decoded.gui_button_tooltip(self, window, button)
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
        self.decoded.leader_trait_name_key(self, token, tag)
    }

    fn decision_name_key(&self, token: &str, tag: &str, cosmetic: &str, ruling_group: &str) -> Result<Option<String>, String> {
        self.decoded.decision_name_key(self, token, tag, cosmetic, ruling_group)
    }

    fn faction_goal_icon(&self, goal: &str) -> Result<Option<String>, String> {
        self.decoded.faction_goal_icon(self, goal)
    }

    fn gui_icon_sprite(&self, window: &str, icon: &str) -> Result<Option<String>, String> {
        self.decoded.gui_icon_sprite(self, window, icon)
    }

    fn leader_trait_required(&self, token: &str) -> Result<Option<i32>, String> {
        self.decoded.leader_trait_required(self, token)
    }

    fn country_name_with(&self, chain: &[dataset::definitions::NamingLook], suffix: &str) -> Result<String, String> {
        self.decoded.country_name_with(self, chain, suffix)
    }

    fn war_goal_name_prefix(&self, goal_type: &str) -> Result<String, String> {
        self.decoded.war_goal_name_prefix(self, goal_type)
    }

    fn event(&self, token: &str) -> Result<Option<dataset::definitions::Event>, String> {
        self.decoded.event(self, token)
    }

    fn decision_icon(&self, token: &str) -> Result<Option<String>, String> {
        self.decoded.decision_icon(self, token)
    }

    fn division_name_group(&self, group: &[u8], order: i32, ordered: bool) -> Result<String, String> {
        self.decoded.division_name_group(self, group, order, ordered)
    }

    fn medal(&self, ordinal: i32, token: &str) -> Result<Option<dataset::definitions::Medal>, String> {
        self.decoded.medal(self, ordinal, token)
    }

    fn define_fixed5_array(&self, section: &str, name: &str) -> Result<Vec<i64>, String> {
        self.decoded.define_fixed5_array(self, section, name)
    }

    fn focus_details(&self, token: &str, continuous: bool, tag: Option<&str>) -> Result<Option<dataset::definitions::FocusDetails>, String> {
        self.decoded.focus_details(self, token, continuous, tag)
    }

    fn idea_categories(&self) -> Result<dataset::definitions::IdeaCategories, String> {
        self.decoded.idea_categories(self)
    }

    fn idea_category_info(&self, name: &str) -> Result<Option<dataset::definitions::IdeaCategory>, String> {
        self.decoded.idea_category_info(self, name)
    }

    fn idea_icon(&self, token: &str, character: Option<&str>, tag: Option<&str>) -> Result<Option<dataset::definitions::IconAsset>, String> {
        self.decoded.idea_icon(self, token, character, tag)
    }

    fn idea_description_key(&self, token: &str) -> Result<Option<String>, String> {
        self.decoded.idea_description_key(self, token)
    }

    fn character_info(&self, script_token: &str) -> Result<Option<dataset::definitions::CharacterInfo>, String> {
        self.decoded.character_info(self, script_token)
    }

    fn advisor_character(&self, idea_token: &str) -> Result<Option<dataset::definitions::AdvisorRole>, String> {
        self.decoded.advisor_character(self, idea_token)
    }

    fn province_strategic_region(&self, province: u32) -> Result<Option<u32>, String> {
        self.decoded.province_strategic_region(self, province)
    }

    fn province_state(&self, province: u32) -> Result<Option<u32>, String> {
        self.decoded.province_state(self, province)
    }

    fn research_folders(&self) -> Result<Vec<dataset::definitions::ResearchFolder>, String> {
        self.research_folders_decided().cloned()
    }

    fn technology_details(&self, token: &str, database_index: Option<u32>) -> Result<Option<dataset::definitions::TechnologyDetails>, String> {
        let index = self.decoded.technologies(self)?;
        let folders = self.research_folders_decided()?;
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
        let folder = recording_facts::definitions::resolve_folder(&entry.folders, folders, |key| {
            format!("technology {token} is placed in research folder {key} whose availability cannot be decided from content before any available folder")
        });
        let icon = self.decoded.technology_icon(self, token);
        Ok(Some(dataset::definitions::TechnologyDetails { name_key, folder, icon }))
    }

    fn doctrine_folders(&self) -> Result<Vec<String>, String> {
        self.decoded.doctrine_folders(self)
    }

    fn doctrine_folder(&self, token: &str) -> Result<Option<dataset::definitions::DoctrineFolderInfo>, String> {
        self.decoded.doctrine_folder(self, token)
    }

    fn doctrine_grand(&self, token: &str) -> Result<Option<dataset::definitions::DoctrineChoice>, String> {
        self.decoded.doctrine_grand(self, token)
    }

    fn doctrine_track_name_key(&self, grand_token: &str, track_ordinal: usize) -> Result<Option<String>, String> {
        self.decoded.doctrine_track_name_key(self, grand_token, track_ordinal)
    }

    fn doctrine_sub(&self, token: &str) -> Result<Option<dataset::definitions::DoctrineSubInfo>, String> {
        self.decoded.doctrine_sub(self, token)
    }

    fn special_project(&self, token: &str, tag: Option<&str>) -> Result<Option<dataset::definitions::SpecialProjectInfo>, String> {
        self.decoded.special_project(self, token, tag)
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
        self.decoded.faction_upgrade_name_key(self, token)
    }

    fn faction_upgrade_group_name_key(&self, token: &str) -> Result<Option<String>, String> {
        self.decoded.faction_upgrade_group_name_key(self, token)
    }

    fn province_terrain(&self, province: u32) -> Result<Option<String>, String> {
        self.decoded.province_terrain(self, province)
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
    language_of(&replay.identity)
}

pub fn language_of(identity: &replay_data::identity::Identity) -> String {
    let language = &identity.language;
    language.strip_prefix("l_").unwrap_or(language).to_owned()
}

pub use recording_facts::check_verification;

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
    check_identities(
        &replay.identity,
        replay.sessions.iter().map(|session| &session.identity),
        allow_unverified,
        warnings,
    )
}

pub fn check_identities<'a>(
    recording: &replay_data::identity::Identity,
    sessions: impl IntoIterator<Item = &'a replay_data::identity::Identity>,
    allow_unverified: bool,
    warnings: &mut Vec<String>,
) -> io::Result<()> {
    check_verification("recording", &recording.verification, allow_unverified, warnings)?;
    for session in sessions {
        check_verification("session", &session.verification, allow_unverified, warnings)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {

    macro_rules! same {
        ($old:expr, $new:expr, $($call:tt)+) => {
            assert_eq!($new.$($call)+, $old.$($call)+, "the recording's own pack answers {} as today", stringify!($($call)+))
        };
    }

    fn pack_facts(source: &crate::Source) -> dataset::Facts {
        let replay = source.replay_ref();
        let at = replay.fact_packs.len() - 1;
        let mut pack = vec![0; usize::try_from(replay.fact_packs[at].stored).unwrap()];
        replay.read_facts(at, 0, &mut pack).unwrap();
        recording_facts::facts(Some((recording_facts::SESSION_FACTS_FORMAT, std::sync::Arc::new(pack))), Some(&replay.identity), None)
    }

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
        let pack = pack_facts(&source);
        let new = &*pack.definitions;
        same!(definitions, new, idea("zz_quill_act"));
        same!(definitions, new, idea("zz_ink_act"));
        same!(definitions, new, idea("zz_absent"));
        same!(definitions, new, idea_category("zz_seat"));
        same!(definitions, new, idea_category("zz_nowhere"));
        same!(definitions, new, decision("zz_buy_ink"));
        same!(definitions, new, decision("zz_absent"));
        same!(definitions, new, focus("zz_inkwell_focus"));
        same!(definitions, new, focus("zz_absent"));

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
    fn a_designs_picture_is_chosen_from_the_recordings_own_content_as_today() {
        use dataset::definitions::{Picture, RecordedIcon, VariantIconQuery};
        crate::test_fixtures::game::enter();
        let root = std::env::temp_dir().join(format!("bp-defs-pictures-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("map")).unwrap();
        let mut bmp = vec![0_u8; 58];
        bmp[..2].copy_from_slice(b"BM");
        for (at, value) in [(2, 58_u32), (10, 54), (14, 40), (18, 1), (22, 1)] {
            bmp[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        bmp[26..28].copy_from_slice(&1_u16.to_le_bytes());
        bmp[28..30].copy_from_slice(&24_u16.to_le_bytes());
        bmp[54..57].copy_from_slice(&[0, 0, 1]);
        std::fs::write(root.join("map/provinces.bmp"), bmp).unwrap();
        let (path, options) = crate::test_fixtures::recording_with_facts(
            &root,
            &[
                ("common/defines/zz.lua", "NDefines={NGame={MAX_SCRIPTED_LOC_RECURSION=23},NBuildings={MAX_BUILDING_LEVELS=13}}"),
                ("map/default.map", "definitions=definition.csv provinces=provinces.bmp terrain=terrain.bmp rivers=rivers.bmp heightmap=heightmap.bmp tree_definition=trees.bmp continent=continent.txt"),
                ("map/definition.csv", "0;0;0;0;land;false;unknown;0\n1;1;0;0;land;false;unknown;0\n"),
                ("map/continent.txt", "continents={zz_continent}"),
                ("common/units/equipment/zz.txt", "equipments={ zz_rifle={ is_archetype=yes type=infantry } zz_rifle_1={ archetype=zz_rifle } }"),
                ("gfx/interface/equipmentdesigner/graphic_db/zz.txt", "default = { zz_rifle_1 = { pool = { icons = { GFX_zz_rifle_pooled } } } }"),
                ("interface/zz_equipment.gfx", "spriteTypes={ spriteType={ name=\"GFX_zz_rifle_medium\" texturefile=\"gfx/zz/rifle.dds\" } spriteType={ name=\"GFX_zz_rifle_pooled\" texturefile=\"gfx/zz/pooled.dds\" } }"),
            ],
        );
        let key = crate::SourceKey { source_id: "definitions-pictures-test".into(), revision: path.display().to_string() };
        let source = std::sync::Arc::new(crate::Source::open_choosing(key, path, &std::collections::BTreeMap::new(), &std::sync::atomic::AtomicBool::new(false)).unwrap());
        let today = super::definitions(&source, Some(&options));
        let recorded = crate::products::equipment_icon::recorded_pictures(pack_facts(&source));
        let new = &*recorded.definitions;
        let query = |entry: RecordedIcon| VariantIconQuery { equipment: "zz_rifle_1".to_owned(), entry, capital: false, designer: Ok(None), owner: Ok(None) };
        let named = query(RecordedIcon::Sprite("GFX_zz_rifle_medium".to_owned()));
        assert_eq!(new.variant_icon(&named), Ok(Some(Picture::Sprite("GFX_zz_rifle_medium".to_owned()))), "a design's recorded sprite is its picture");
        same!(today, new, variant_icon(&named));
        same!(today, new, variant_icon(&query(RecordedIcon::Pool)));
        same!(today, new, variant_icon(&query(RecordedIcon::Sprite("GFX_zz_absent".to_owned()))));
        same!(today, new, variant_icon(&query(RecordedIcon::Inactive)));
        let unknown = VariantIconQuery { equipment: "zz_absent_equipment".to_owned(), ..named };
        assert!(new.variant_icon(&unknown).is_err_and(|why| why.contains("zz_absent_equipment")), "equipment the recording does not hold is refused by name");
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

        assert_eq!(defs.define_fixed5("NNavy", "DOMINANCE_CONTROLLED_THRESHOLD_RATIO"), Ok(73_000));
        assert_eq!(defs.define_i32("NOperatives", "OPERATIVE_CAPTURE_DURATION_IN_DAYS"), Ok(47));
        assert!(defs.define_i32("NOperatives", "ZZ_ABSENT_DEFINE").is_err(), "a missing define must be an error, never a default zero");
        assert!(defs.define_fixed5("NNavy", "ZZ_ABSENT_DEFINE").is_err());
        let pack = pack_facts(&source);
        let new = &*pack.definitions;
        same!(defs, new, define_fixed5("NNavy", "DOMINANCE_CONTROLLED_THRESHOLD_RATIO"));
        same!(defs, new, define_fixed5("NNavy", "ZZ_ABSENT_DEFINE"));
        same!(defs, new, define_i32("NOperatives", "OPERATIVE_CAPTURE_DURATION_IN_DAYS"));
        same!(defs, new, define_i32("NOperatives", "ZZ_ABSENT_DEFINE"));

        assert_eq!(defs.leader_trait(0).unwrap(), None);
        assert_eq!(defs.leader_trait(1).unwrap().map(|t| t.token), Some("zz_sharp_eye".to_owned()));
        assert_eq!(defs.leader_skill_cost(1, 3), Ok(Some(250)));
        assert_eq!(defs.leader_skill_cost(2, 3), Ok(None));
        same!(defs, new, leader_skill_cost(1, 3));
        same!(defs, new, leader_skill_cost(2, 3));
        same!(defs, new, leader_trait_required("zz_sharp_eye"));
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

        for id in [1, 2, 99] {
            same!(defs, new, strategic_region(id));
        }
        for terrain in ["zz_shoals", "ocean", "zz_absent"] {
            same!(defs, new, terrain(terrain));
        }
        same!(defs, new, naval_terrain_minimum(Some("zz_shoals")));
        same!(defs, new, state(10));
        same!(defs, new, state(99));
        same!(defs, new, building("rail_way"));
        same!(defs, new, building("zz_rocket_pad"));
        same!(defs, new, building("zz_absent"));
        for province in [0, 1, 2, 9] {
            same!(defs, new, province_strategic_region(province));
            same!(defs, new, province_state(province));
            same!(defs, new, province_terrain(province));
        }
        same!(defs, new, leader_trait(0));
        same!(defs, new, leader_trait(1));
        same!(defs, new, operation("zz_op_heist"));
        same!(defs, new, operation("zz_absent"));
        for sprite in ["GFX_KQA_ace_Vex_Tarn", "GFX_zz_absent", "GFX_zz_bad"] {
            same!(defs, new, sprite(sprite));
        }
        for ideology in ["zz_solar", "ZZ_LUNAR", "zz_absent"] {
            same!(defs, new, ideology(ideology));
        }
        same!(defs, new, power_balance("zz_council_bop"));
        same!(defs, new, power_balance("zz_absent"));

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
        let pack = pack_facts(&source);
        let new = &*pack.definitions;
        for unit in ["zz_pikemen", "zz_skiff", "zz_barge", "zz_wing_glider", "zz_absent"] {
            same!(defs, new, sub_unit(unit));
        }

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
        for (token, tag) in [("zz_charter_idea", "KQA"), ("zz_charter_idea", "ZZB"), ("zz_unnamed_counsel", "KQA"), ("zz_absent", "KQA")] {
            same!(defs, new, idea_name(query(token, tag)));
        }

        assert_eq!(defs.leader_trait_name_key("zz_keen_eye", "KQA").unwrap().as_deref(), Some("KQA_zz_keen_eye"));
        assert_eq!(defs.leader_trait_name_key("zz_keen_eye", "ZZB").unwrap().as_deref(), Some("zz_keen_eye"));
        assert_eq!(defs.leader_trait_name_key("zz_absent", "KQA").unwrap(), None);
        assert_eq!(defs.leader_trait_required("zz_keen_eye").unwrap(), Some(500));
        assert_eq!(defs.leader_trait_required("zz_absent").unwrap(), None);
        same!(defs, new, leader_trait_required("zz_keen_eye"));
        same!(defs, new, leader_trait_required("zz_absent"));

        assert_eq!(defs.decision_name_key("zz_muster_act", "KQA", "KQA_COS", "zz_solar").unwrap().as_deref(), Some("KQA_COS_zz_muster_act_zz_solar"));
        assert_eq!(defs.decision_name_key("zz_muster_act", "KQA", "", "zz_lunar").unwrap().as_deref(), Some("KQA_zz_muster_act"));
        assert_eq!(defs.decision_name_key("zz_muster_act", "ZZB", "", "").unwrap().as_deref(), Some("zz_muster_act"));
        assert_eq!(defs.decision_name_key("zz_absent", "KQA", "", "").unwrap(), None);

        assert_eq!(defs.faction_goal_icon("zz_banner_goal").unwrap().as_deref(), Some("GFX_zz_goal_banner"));
        assert!(defs.faction_goal_icon("zz_missing_sprite_goal").is_err());
        assert!(defs.faction_goal_icon("zz_groupless_goal").is_err());
        assert_eq!(defs.faction_goal_icon("zz_absent").unwrap(), None);

        for chain in [vec![look(None)], vec![look(Some(b"zz_solar"))], vec![]] {
            same!(defs, new, country_name_with(&chain, "_ADJ"));
        }
        same!(defs, new, war_goal_name_prefix("zz_claim"));
        same!(defs, new, war_goal_name_prefix("zz_absent"));
        for equipment in ["zz_pike_eq_0", "zz_absent"] {
            same!(defs, new, equipment_archetype(equipment));
        }
        for archetype in ["zz_glider_eq", "zz_blimp_eq", "zz_absent"] {
            same!(defs, new, air_archetype_order(archetype));
        }
        for (archetype, tag) in [("zz_pike_eq", "KQA"), ("zz_pike_eq", "ZZB"), ("zz_lantern_eq", "KQA"), ("zz_blimp_eq", "KQA")] {
            same!(defs, new, equipment_type_icon(archetype, Some(tag)));
        }
        for button in ["low_prio", "high_prio", "zz_no_button"] {
            same!(defs, new, gui_button_tooltip("military_deployment_conveyor_view", button));
        }
        for icon in ["zz_skill_bg", "zz_no_icon"] {
            same!(defs, new, gui_icon_sprite("military_deployment_conveyor_view", icon));
        }
        for (token, tag) in [("zz_keen_eye", "KQA"), ("zz_keen_eye", "ZZB"), ("zz_absent", "KQA")] {
            same!(defs, new, leader_trait_name_key(token, tag));
        }
        for (token, tag, cosmetic, group) in [("zz_muster_act", "KQA", "KQA_COS", "zz_solar"), ("zz_muster_act", "KQA", "", "zz_lunar"), ("zz_muster_act", "ZZB", "", ""), ("zz_absent", "KQA", "", "")] {
            same!(defs, new, decision_name_key(token, tag, cosmetic, group));
        }
        for goal in ["zz_banner_goal", "zz_missing_sprite_goal", "zz_groupless_goal", "zz_absent"] {
            same!(defs, new, faction_goal_icon(goal));
        }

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

        let pack = pack_facts(&source);
        let new = &*pack.definitions;
        for event in ["zz_ev.1", "zz_ev.2", "zz_ev.99", "zz_unknown.1"] {
            same!(defs, new, event(event));
        }
        for decision in ["zz_dec_named", "zz_dec_authored", "zz_dec_triggered_direct", "zz_dec_triggered_ambiguous", "zz_dec_fallback", "zz_dec_absent"] {
            same!(defs, new, decision_icon(decision));
        }

        drop(source);
        let _ = std::fs::remove_dir_all(&root);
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
        let pack = pack_facts(&source);
        let new = &*pack.definitions;
        same!(defs, new, define_fixed5_array("NMilitary", "UNIT_EXP_LEVELS"));
        same!(defs, new, define_fixed5_array("NMilitary", "ZZ_ABSENT_ARRAY"));
        for (group, order, ordered) in [(&b"ZZ_INF_GROUP"[..], 1, true), (b"ZZ_INF_GROUP", 3, true), (b"ZZ_INF_GROUP", 5, true), (b"ZZ_INF_GROUP", 0, false), (b"ZZ_ABSENT_GROUP", 1, true)] {
            same!(defs, new, division_name_group(group, order, ordered));
        }
        for (ordinal, token) in [(1, "zz_iron_quill"), (2, "zz_plain_pin"), (1, "zz_plain_pin"), (9, "zz_iron_quill")] {
            same!(defs, new, medal(ordinal, token));
        }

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

        let pack = pack_facts(&source);
        let new = &*pack.definitions;
        for (token, continuous, tag) in [("zz_charter", false, Some("KRR")), ("zz_override", false, Some("KRR")), ("zz_override", false, Some("MNN")), ("zz_triggered", false, Some("KRR")), ("zz_nocost", false, None), ("zz_cont", true, Some("KRR")), ("zz_cont", false, None), ("zz_absent", false, None)] {
            same!(defs, new, focus_details(token, continuous, tag));
        }
        for name in ["zz_country", "zz_advisor", "zz_economy", "zz_absent"] {
            same!(defs, new, idea_category_info(name));
        }
        for (token, character, tag) in [("zz_rain_spirit", None, Some("KRR")), ("zz_rain_spirit", None, Some("MNN")), ("zz_adv_kestrel", Some("zz_char_kestrel"), Some("KRR")), ("zz_adv_tex", None, None), ("zz_absent", None, None)] {
            same!(defs, new, idea_icon(token, character, tag));
        }
        for token in ["zz_rain_spirit", "zz_open_ledger", "zz_absent"] {
            same!(defs, new, idea(token));
            same!(defs, new, idea_description_key(token));
        }
        for token in ["zz_char_kestrel", "zz_char_tex", "zz_absent"] {
            same!(defs, new, character_info(token));
        }
        for token in ["zz_adv_kestrel", "zz_adv_tex", "zz_absent"] {
            same!(defs, new, advisor_character(token));
        }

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
        let pack = pack_facts(&source);
        let new = &*pack.definitions;
        for province in [1, 2, 3, 4] {
            same!(defs, new, province_strategic_region(province));
            same!(defs, new, province_state(province));
        }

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
        let pack = pack_facts(&source);
        let new = &*pack.definitions;
        for (token, tag) in [("zz_sp_prism", Some("KRR")), ("zz_sp_prism", Some("MNN")), ("zz_sp_turbine", Some("KRR")), ("zz_sp_turbine", Some("MNN")), ("zz_sp_bad_spec", None), ("zz_sp_unknown", None)] {
            same!(defs, new, special_project(token, tag));
        }
        for token in ["zz_grand_spear", "zz_absent"] {
            same!(defs, new, doctrine_grand(token));
        }
        for ordinal in [0, 1, 7] {
            same!(defs, new, doctrine_track_name_key("zz_grand_spear", ordinal));
        }
        for token in ["zz_sub_flank", "zz_absent"] {
            same!(defs, new, doctrine_sub(token));
        }
        for token in ["zz_optic_relay", "zz_prism_tech", "zz_unknown_tech"] {
            let (old, pack) = (defs.technology_details(token, None).unwrap(), new.technology_details(token, None).unwrap());
            assert_eq!(pack.as_ref().map(|t| &t.icon), old.as_ref().map(|t| &t.icon), "{token}: the pack places the technology's icon as today");
            assert_eq!(pack.as_ref().map(|t| &t.name_key), old.as_ref().map(|t| &t.name_key), "{token}: the pack names the technology as today");
        }
        assert_eq!(new.technology_details("zz_optic_relay", None).unwrap().unwrap().folder, relay.folder, "a folder with no availability trigger is decided from the pack as today");
        assert_eq!(new.technology_details("zz_prism_tech", None).unwrap().unwrap().folder, Err(recording_facts::definitions::FOLDER_BY_TRIGGER.to_owned()), "a technology placed first in a folder with a trigger is not recorded, by name");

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
        let pack = pack_facts(&source);
        let new = &*pack.definitions;
        for token in ["zz_grp_armor", "zz_grp_unnamed", "zz_grp_absent"] {
            same!(defs, new, faction_upgrade_group_name_key(token));
        }
        for token in ["zz_upg_steel", "zz_upg_bare", "zz_upg_missing"] {
            same!(defs, new, faction_upgrade_name_key(token));
        }
        for goal in ["zz_goal_unity", "zz_absent"] {
            same!(defs, new, faction_goal_icon(goal));
        }

        drop(source);
        let _ = std::fs::remove_dir_all(&root);
    }
}

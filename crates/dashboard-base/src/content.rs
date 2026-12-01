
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
        let decisions = loaded(&self.decisions, || {
            let layers = self.layers()?;
            self.source.in_scope(|| content_reader_politics::decisions::read_shared(layers)).map_err(|error| format!("The recording's decisions are unreadable: {error}"))
        })?;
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
        let goals = loaded(&self.goals, || content_reader_politics::faction_goals::cached(self.layers()?))?;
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
        let sprites = loaded(&self.sprites, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| content_reader_gfx::gfx::read(layers))
                .map_err(|error| format!("The recording's sprite catalogue is unreadable: {error}"))
        })?;
        Ok(sprites.find(name)?.map(|sprite| dataset::definitions::Sprite {
            texture: sprite.texture.clone(),
            frames: sprite.frames,
        }))
    }

    fn digest(&self, hash: &mut blake3::Hasher) {
        let language = recorded_language(self.source.replay_ref());
        hash.update(b"recorded-definitions/v1");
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
}

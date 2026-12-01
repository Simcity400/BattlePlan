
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
    politics: Loaded<Arc<crate::products::politics_content::PoliticsContent>>,
    decisions: Loaded<Arc<content_reader_politics::decisions::Database>>,
    focuses: Loaded<content_reader_focus::focus::Focuses>,
    traits: Loaded<content_reader_key_names::unit_leader::Traits>,
    operations: Loaded<content_reader_military::intelligence::Intelligence>,
    templates: Loaded<Arc<content_reader_politics::faction_templates::Catalog>>,
    goals: Loaded<Arc<content_reader_politics::faction_goals::Catalog>>,
}

fn loaded<T>(held: &Loaded<T>, load: impl FnOnce() -> Result<T, String>) -> Result<&T, String> {
    held.get_or_init(load).as_ref().map_err(Clone::clone)
}

impl RecordedDefinitions {
    fn politics(&self) -> Result<&crate::products::politics_content::PoliticsContent, String> {
        loaded(&self.politics, || {
            self.source
                .in_scope(|| crate::products::politics_content::politics_content(&self.source, &self.options))
                .map_err(|error| format!("The recording's politics content is unreadable: {error}"))
        })
        .map(|politics| &**politics)
    }

    fn layers(&self) -> Result<&content_reader_layers::ResolvedLayers, String> {
        Ok(&self.politics()?.catalogue.content.layers)
    }

    fn bound(&self, bound: &content_reader_script::localization_binding::BoundLocalization, token_of: &mut dataset::definitions::TokenOf<'_>) -> Result<String, String> {
        if bound.is_empty() {
            return Ok(String::new());
        }
        let localisation = &self.politics()?.catalogue.localisation;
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
        let traits = loaded(&self.traits, || {
            let layers = self.layers()?;
            self.source
                .in_scope(|| content_reader_key_names::unit_leader::Leaders::<String>::load(layers, &|_| None))
                .map(|leaders| leaders.traits)
                .map_err(|error| format!("The recording's leader traits are unreadable: {error}"))
        })?;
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
    dataset::definitions::Definitions::with_source(Arc::new(RecordedDefinitions {
        source: Arc::clone(source),
        options: content.clone(),
        politics: Default::default(),
        decisions: Default::default(),
        focuses: Default::default(),
        traits: Default::default(),
        operations: Default::default(),
        templates: Default::default(),
        goals: Default::default(),
    }))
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
        let source = std::sync::Arc::new(crate::Source::open_choosing(key, path.clone(), &std::collections::BTreeMap::new(), &std::sync::atomic::AtomicBool::new(false)).unwrap());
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
        let recorded = super::RecordedDefinitions {
            source: std::sync::Arc::clone(&source),
            options: options.clone(),
            politics: Default::default(),
            decisions: Default::default(),
            focuses: Default::default(),
            traits: Default::default(),
            operations: Default::default(),
            templates: Default::default(),
            goals: Default::default(),
        };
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

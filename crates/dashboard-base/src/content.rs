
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

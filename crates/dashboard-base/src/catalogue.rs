pub use dashboard_text::catalogue::*;

use crate::{content, products::ContentOptions};
use dashboard_core::presentation::Presentation;
use content_reader_layers::content::ResolvedContent;
use content_reader_localisation::localisation;
use dashboard_text::scripted_text::ScriptedContent;
use std::{io, sync::Arc};

#[expect(clippy::too_many_arguments, reason = "the parts of a catalogue each format reads its own way")]
fn assembled(
    content: Arc<ResolvedContent>,
    presentation: Presentation,
    localisation: Arc<localisation::Localisation>,
    sprites: content_reader_gfx::gfx::SpriteSet,
    verification: Vec<String>,
    warnings: Vec<String>,
    recorded_language: String,
    settings: &Settings,
) -> Catalogue {
    let gui_decode = settings
        .as_ref()
        .map(|&force_pow2_textures| content_reader_image::native::Decode {
            force_pow2_textures,
        })
        .map_err(|why| format!("settings.txt is unavailable: {why}"));
    Catalogue::from_parts(
        content,
        presentation,
        localisation,
        sprites,
        verification,
        warnings,
        recorded_language,
        gui_decode,
        Some(dashboard_effects::effect_describer),
    )
}

pub fn installed<'a>(
    content: Arc<ResolvedContent>,
    recording: &replay_data::identity::Identity,
    sessions: impl IntoIterator<Item = &'a replay_data::identity::Identity>,
    options: &ContentOptions,
) -> io::Result<Catalogue> {
    let mut verification = Vec::new();
    content::check_identities(recording, sessions, options.allow_unverified, &mut verification)?;
    let recorded_language = content::language_of(recording);
    let cache = &options.options.cache_dir;
    let localisation = localisation::read_shared(&content.layers, &recorded_language, |layers, language| localisation::read_cached(layers, language, cache))?;
    let sprites = content.layers.artwork("interface sprites", content_reader_gfx::gfx::read)?;
    content.layers.release_caches();
    Ok(assembled(content, Presentation::default(), localisation, sprites, verification, Vec::new(), recorded_language, &settings(options)))
}

pub fn installed_art<'a>(
    content: Arc<ResolvedContent>,
    recording: &replay_data::identity::Identity,
    sessions: impl IntoIterator<Item = &'a replay_data::identity::Identity>,
    options: &ContentOptions,
) -> io::Result<Catalogue> {
    let mut verification = Vec::new();
    content::check_identities(recording, sessions, options.allow_unverified, &mut verification)?;
    let recorded_language = content::language_of(recording);
    let sprites = content.layers.artwork("interface sprites", content_reader_gfx::gfx::read)?;
    content.layers.release_caches();
    Ok(assembled(content, Presentation::default(), Arc::new(localisation::Localisation::default()), sprites, verification, Vec::new(), recorded_language, &settings(options)))
}

pub fn read_scripted_content(
    content: Arc<content_reader_layers::content::ResolvedContent>,
    recorded_language: String,
) -> Result<ScriptedContent, String> {
    ScriptedContent::read(content, recorded_language)
        .map(|scripted| scripted.with_effect_describer(dashboard_effects::effect_describer))
}

pub type Settings = Result<bool, String>;

fn settings(options: &ContentOptions) -> Settings {
    content_reader_settings::settings::read_keys(&options.options.user_dir)
        .map(|keys| keys.force_pow2_textures())
        .map_err(|why| why.to_string())
}

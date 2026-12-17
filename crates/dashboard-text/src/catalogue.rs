use content_reader_politics::faction_templates::FactionTemplateProducts as _;

use crate::scripted_text::EffectDescriberFactory;
use crate::{artwork::png_url, invalid};
use content_reader_defines::defines::{Defines, LayerDefines};
use dashboard_core::{
    findings::{Finding, Kind},
    presentation::Presentation,
};
use content_reader_layers::content::diagnostics::{self, Diagnostics, Once};
use content_reader_layers::{ResolvedLayers, content::ResolvedContent};
use content_reader_gui::gui::native::{resources, sprites::Plain};
use content_reader_gfx::gfx::SpriteSet;
use content_reader_image::{Rgba8Image, native::Decode};
use content_reader_localisation::{localisation::Argument, localisation::Localisation};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::{Arc, Mutex},
};

#[derive(Clone, Debug)]
pub struct ContentError(Arc<io::Error>);
impl From<io::Error> for ContentError {
    fn from(error: io::Error) -> Self {
        Self(Arc::new(error))
    }
}
impl ContentError {
    pub fn error(&self) -> io::Error {
        io::Error::new(self.0.kind(), Arc::clone(&self.0))
    }
}

fn is_kept_error(error: &io::Error) -> bool {
    content_reader_parser::fields::is_content_error(error)
        || dashboard_core::refusal(error).is_some()
}

pub struct CachedResult<T> {
    value: Mutex<Option<Result<Arc<T>, ContentError>>>,
    noted: Mutex<OwnRefusals>,
    #[cfg(feature = "test-support")]
    loads: std::sync::atomic::AtomicUsize,
}
impl<T> Default for CachedResult<T> {
    fn default() -> Self {
        Self {
            value: Mutex::new(None),
            noted: Mutex::default(),
            #[cfg(feature = "test-support")]
            loads: Default::default(),
        }
    }
}
impl<T> CachedResult<T> {
    pub fn get(&self) -> Option<io::Result<Arc<T>>> {
        let value = self.value.lock().unwrap_or_else(|error| error.into_inner());
        let result = value.as_ref()?;
        credit(&self.noted.lock().unwrap_or_else(|error| error.into_inner()));
        Some(result.as_ref().map(Arc::clone).map_err(ContentError::error))
    }

    pub fn get_or_init(&self, read: impl FnOnce() -> io::Result<T>) -> io::Result<Arc<T>> {
        self.get_or_init_shared(|| read().map(Arc::new))
    }

    pub fn get_or_init_shared(&self, read: impl FnOnce() -> io::Result<Arc<T>>) -> io::Result<Arc<T>> {
        let mut value = self.value.lock().unwrap_or_else(|error| error.into_inner());
        if value.is_none() {
            #[cfg(feature = "test-support")]
            self.loads
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let (result, noted) = capture(read);
            match result {
                Ok(loaded) => {
                    *self.noted.lock().unwrap_or_else(|error| error.into_inner()) = noted;
                    *value = Some(Ok(loaded));
                }
                Err(error) if is_kept_error(&error) => {
                    *self.noted.lock().unwrap_or_else(|error| error.into_inner()) = noted;
                    *value = Some(Err(ContentError::from(error)));
                }
                Err(error) => return Err(error),
            }
        } else {
            credit(&self.noted.lock().unwrap_or_else(|error| error.into_inner()));
        }
        value
            .as_ref()
            .expect("database result retained")
            .as_ref()
            .map(Arc::clone)
            .map_err(ContentError::error)
    }

    #[cfg(feature = "test-support")]
    pub fn loads(&self) -> usize {
        self.loads.load(std::sync::atomic::Ordering::Relaxed)
    }
}


#[derive(Clone)]
pub struct Drawn<T> {
    value: T,
    noted: OwnRefusals,
}

impl<T> Drawn<T> {
    pub fn new(render: impl FnOnce() -> T) -> Self {
        let (value, noted) = capture(render);
        Self { value, noted }
    }

    pub fn try_new<E>(render: impl FnOnce() -> Result<T, E>) -> Result<Self, E> {
        let (value, noted) = capture(render);
        match value {
            Ok(value) => Ok(Self { value, noted }),
            Err(error) => {
                credit(&noted);
                Err(error)
            }
        }
    }

    pub fn get(&self) -> &T {
        credit(&self.noted);
        &self.value
    }
}

pub fn created_gui_sprite<'a>(
    sprites: &'a SpriteSet,
    name: &str,
) -> io::Result<&'a content_reader_gfx::gfx::SpriteType> {
    if let Some(sprite) = sprites.find(name).map_err(invalid)? {
        return Ok(sprite);
    }
    let fallback = std::str::from_utf8(content_reader_gui::gui::native::resources::FALLBACK_SPRITE)
        .expect("the executable's fallback sprite literal is ASCII");
    sprites
        .lookup(fallback)
        .map_err(|why| invalid(format!("{name} is not declared, and its fallback: {why}")))
}

pub fn text_icon_sprite<'a>(
    sprites: &'a SpriteSet,
    alias: &str,
) -> io::Result<&'a content_reader_gfx::gfx::SpriteType> {
    let prefixed = format!("GFX_{alias}");
    if let Some(sprite) = sprites.find(&prefixed).map_err(invalid)? {
        return Ok(sprite);
    }
    sprites.lookup(alias).map_err(invalid)
}

pub fn text_icon<'a>(
    sprites: &'a SpriteSet,
    name: &str,
) -> io::Result<(&'a content_reader_gfx::gfx::SpriteType, u32)> {
    let stem = name.split_once('|').map_or(name, |(stem, _)| stem);
    let frame = u32::try_from(content_reader_localisation::localisation::icon_lookup(name).1.unwrap_or(0))
        .map_err(|_| invalid(format!("Text icon {name} names no frame")))?;
    Ok((text_icon_sprite(sprites, stem)?, frame))
}

pub use content_reader_localisation::localisation::{View, elide_scripted, localised, localised_with};





fn localised_with_reason(
    localisation: &Localisation,
    key: &str,
    arguments: &[(&str, Argument<'_>)],
    view: View,
    country_kind: Kind,
) -> (Result<String, Box<Finding>>, Vec<Finding>) {
    localised_with_renderer(localisation, key, arguments, |text| {
        scripted(text, view, country_kind).map_err(|reason| {
            let aggregate = if country_kind == Kind::Offline {
                "scripted localisation needs recorded country context; unavailable offline"
            } else {
                "scripted localisation is not evaluated because this product does not pass a country"
            };
            Box::new(Finding::grouped(
                country_kind,
                key,
                aggregate,
                format!("localisation {key} holds {reason}"),
            ))
        })
    })
}

fn localised_with_renderer(
    localisation: &Localisation,
    key: &str,
    arguments: &[(&str, Argument<'_>)],
    render: impl FnOnce(&str) -> Result<(String, Option<&'static str>), Box<Finding>>,
) -> (Result<String, Box<Finding>>, Vec<Finding>) {
    let (text, fallbacks) = localisation.localise_with_fallbacks(key.as_bytes(), arguments);
    let mut findings: Vec<_> = fallbacks
        .into_iter()
        .map(|reason| Finding::new(Kind::Content, key, reason))
        .collect();
    let text = text
        .map_err(|why| {
            Box::new(Finding::grouped(
                Kind::Refused,
                key,
                "native localisation text refused",
                why.to_string(),
            ))
        })
        .and_then(|text| {
            let (text, fallback) = render(&text)?;
            if let Some(reason) = fallback {
                findings.push(Finding::new(
                    Kind::Content,
                    key,
                    format!("localisation {key} holds {reason}"),
                ));
            }
            plain_text(&text).map_err(|why| {
                Box::new(Finding::grouped(
                    Kind::Unsupported,
                    key,
                    &format!("localisation holds {why}"),
                    format!("localisation {key} holds {why}"),
                ))
            })
        });
    (text, findings)
}

fn scripted(
    text: &str,
    view: View,
    country_kind: Kind,
) -> Result<(String, Option<&'static str>), String> {
    content_reader_localisation::localisation::scripted(text, view, country_kind == Kind::Offline)
}
pub fn localised_in(
    localisation: &Localisation,
    key: &str,
    arguments: &[(&str, Argument<'_>)],
    scripted: &crate::scripted_text::ScriptedText<'_>,
) -> Result<String, String> {
    localised_in_details(localisation, key, arguments, scripted)
        .0
        .map_err(|finding| finding.message)
}

pub fn localised_in_details(
    localisation: &Localisation,
    key: &str,
    arguments: &[(&str, Argument<'_>)],
    scripted: &crate::scripted_text::ScriptedText<'_>,
) -> (Result<String, Box<Finding>>, Vec<Finding>) {
    localised_with_renderer(localisation, key, arguments, |text| {
        scripted
            .expand(text)
            .map(|text| (text, None))
            .map_err(|why| {
                Box::new(Finding::grouped(
                    Kind::Unsupported,
                    key,
                    "recorded-country scripted text unavailable",
                    format!("localisation {key} holds {why}"),
                ))
            })
    })
}

pub use content_reader_localisation::localisation::{display_text, plain_text};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct Refusals(BTreeMap<String, BTreeSet<String>>);

impl Refusals {
    pub fn merge(&mut self, other: &Self) {
        for (reason, identities) in &other.0 {
            self.0
                .entry(reason.clone())
                .or_default()
                .extend(identities.iter().cloned());
        }
    }

    pub fn note(&mut self, reason: impl Into<String>, identity: impl Into<String>) {
        self.0
            .entry(reason.into())
            .or_default()
            .insert(identity.into());
    }

    pub fn counts(&self, what: &str) -> Vec<String> {
        self.0
            .iter()
            .map(|(reason, identities)| format!("{} {what} not shown: {reason}", identities.len()))
            .collect()
    }

    pub fn lines(&self, what: &str) -> Vec<String> {
        self.diagnostic_lines(&format!("{what} not shown"))
    }

    pub fn diagnostic_lines(&self, what: &str) -> Vec<String> {
        self.counted_diagnostic_lines(what)
            .into_iter()
            .map(|(line, _)| line)
            .collect()
    }

    pub fn counted_diagnostic_lines(&self, what: &str) -> Vec<(String, usize)> {
        self.0
            .iter()
            .map(|(reason, identities)| {
                (
                    format!(
                        "{} {what}: {reason}; {}",
                        identities.len(),
                        identities.iter().cloned().collect::<Vec<_>>().join(", ")
                    ),
                    identities.len(),
                )
            })
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub enum Reader {
    Scripted,
    States,
    FactionTemplates,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct OwnRefusals {
    texts: Refusals,
    readers: BTreeSet<Reader>,
    #[serde(default)]
    fallbacks: BTreeSet<String>,
    diagnostics: Diagnostics,
}

impl OwnRefusals {
    pub fn is_empty(&self) -> bool {
        self.texts.is_empty()
            && self.readers.is_empty()
            && self.fallbacks.is_empty()
            && self.diagnostics.is_empty()
    }

    pub fn merge(&mut self, other: &Self) {
        self.texts.merge(&other.texts);
        self.readers.extend(other.readers.iter().copied());
        self.fallbacks.extend(other.fallbacks.iter().cloned());
        self.diagnostics.merge(&other.diagnostics);
    }

    pub fn fallback_line(&self) -> Option<String> {
        content_reader_layers::content::overlay_refusal_line(&self.fallbacks)
    }

    pub fn fallbacks(&self) -> &BTreeSet<String> {
        &self.fallbacks
    }

    pub fn diagnostics(&self) -> &Diagnostics {
        &self.diagnostics
    }

    pub fn readers(&self) -> &BTreeSet<Reader> {
        &self.readers
    }
}

struct Active {
    own: OwnRefusals,
    reports: bool,
    isolated: bool,
}

thread_local! {
    static SCOPES: std::cell::RefCell<Vec<Active>> = const { std::cell::RefCell::new(Vec::new()) };
    static SHARED_READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub fn shared_reads() -> u64 {
    SHARED_READS.with(std::cell::Cell::get)
}

fn read_shared() {
    SHARED_READS.with(|reads| reads.set(reads.get() + 1));
}

fn scoped<T>(own: &mut OwnRefusals, reports: bool, run: impl FnOnce() -> T) -> T {
    scope(own, reports, false, run)
}

fn scope<T>(own: &mut OwnRefusals, reports: bool, isolated: bool, run: impl FnOnce() -> T) -> T {
    let mut diagnostics = own.diagnostics.clone();
    diagnostics::scope(&mut diagnostics, isolated, || {
        struct Exit<'a>(&'a mut OwnRefusals);
        impl Drop for Exit<'_> {
            fn drop(&mut self) {
                if let Some(mut active) = SCOPES.with(|scopes| scopes.borrow_mut().pop()) {
                    active.own.diagnostics = diagnostics::current();
                    active
                        .own
                        .fallbacks
                        .extend(active.own.diagnostics.fallbacks().iter().cloned());
                    *self.0 = active.own;
                }
            }
        }
        SCOPES.with(|scopes| {
            scopes.borrow_mut().push(Active {
                own: std::mem::take(own),
                reports,
                isolated,
            });
        });
        let _exit = Exit(own);
        let (value, fallbacks) = if isolated {
            content_reader_layers::content::observe_overlay_refusals_isolated(run)
        } else {
            content_reader_layers::content::observe_overlay_refusals(run)
        };
        SCOPES.with(|scopes| {
            if let Some(active) = scopes.borrow_mut().last_mut() {
                active.own.fallbacks.extend(fallbacks);
            }
        });
        value
    })
}


pub fn capture<T>(run: impl FnOnce() -> T) -> (T, OwnRefusals) {
    let mut own = OwnRefusals::default();
    let value = scoped(&mut own, false, run);
    (value, own)
}

pub fn capture_isolated<T>(run: impl FnOnce() -> T) -> (T, OwnRefusals) {
    let mut own = OwnRefusals::default();
    let value = scope(&mut own, false, true, run);
    (value, own)
}

fn isolated() -> bool {
    SCOPES.with(|scopes| scopes.borrow().iter().any(|active| active.isolated))
}

fn reached(scopes: &mut [Active]) -> &mut [Active] {
    let from = scopes
        .iter()
        .rposition(|active| active.isolated)
        .unwrap_or(0);
    &mut scopes[from..]
}

pub fn credit(noted: &OwnRefusals) {
    if noted.is_empty() {
        return;
    }
    noted.diagnostics.credit();
    SCOPES.with(|scopes| {
        for active in reached(&mut scopes.borrow_mut()) {
            active.own.merge(noted);
        }
    });
    content_reader_layers::content::credit_overlay_refusals(&noted.fallbacks);
}

pub fn used(reader: Reader) {
    SCOPES.with(|scopes| {
        for active in reached(&mut scopes.borrow_mut()) {
            active.own.readers.insert(reader);
        }
    });
}

fn note_own(reason: &str, identity: &str) {
    SCOPES.with(|scopes| {
        for active in reached(&mut scopes.borrow_mut()) {
            active.own.texts.note(reason, identity);
        }
    });
}

fn reporting<T>(read: impl FnOnce(&OwnRefusals) -> T) -> Option<T> {
    SCOPES.with(|scopes| {
        scopes
            .borrow()
            .iter()
            .rev()
            .find(|active| active.reports)
            .map(|active| read(&active.own))
    })
}




#[cfg(feature = "test-support")]
impl replay_spool::Spooled for Catalogue {
    const RESIDENT: bool = true;

    fn spool(&self, _: &mut replay_spool::Writer<'_>) -> std::io::Result<()> {
        Err(replay_spool::invalid("Content is resident, never written"))
    }

    fn unspool(_: &mut replay_spool::Reader<'_>) -> std::io::Result<Self> {
        Err(replay_spool::invalid("Content is resident, never read"))
    }
}

pub use content_reader_defines::defines::for_layers as defines_for_layers;

pub struct Catalogue {
    pub content: Arc<ResolvedContent>,
    pub presentation: Presentation,
    pub localisation: Arc<Localisation>,
    pub sprites: SpriteSet,
    guis: content_reader_layers::content::ByMode<
        Once<(
            Result<Arc<content_reader_gui::gui::native::Guis>, String>,
            BTreeSet<String>,
        )>,
    >,
    presentation_localisation:
        content_reader_layers::content::ByMode<Once<(Result<Arc<Localisation>, String>, BTreeSet<String>)>>,
    pub gui_decode: Result<content_reader_image::native::Decode, String>,
    pub verification: Vec<String>,
    pub warnings: Vec<String>,
    pub recorded_language: String,
    refused: Mutex<Refusals>,
    findings: Option<Mutex<BTreeSet<Finding>>>,
    effect_describer: Option<EffectDescriberFactory>,
    scripted: Once<Result<crate::scripted_text::ScriptedContent, String>>,
    events: std::sync::OnceLock<content_reader_events::events::LazyEvents>,
    defines: Arc<LayerDefines>,
    war_names: Once<Result<content_reader_wargoals::wargoals::Names, String>>,
    pub state_content: Arc<Once<Result<crate::scripted_text::StateContent, String>>>,
    recorded: Once<Arc<Catalogue>>,
    #[cfg(feature = "test-support")]
    content_loads: std::sync::atomic::AtomicUsize,
}

impl Catalogue {
    pub fn recorded(&self) -> Option<&Arc<Catalogue>> {
        self.recorded.get()
    }


    pub fn guis(&self) -> io::Result<&content_reader_gui::gui::native::Guis> {
        let (guis, fallbacks) = self.guis.current().get_or_init(|| {
            #[cfg(feature = "test-support")]
            self.content_loads
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let (guis, fallbacks) = content_reader_layers::content::observe_overlay_refusals(|| {
                self.content.layers.artwork(
                    "interface windows",
                    |layers| content_reader_gui::gui::native::read_shared_layers(layers, None),
                )
            });
            (guis.map_err(|error| error.to_string()), fallbacks)
        });
        content_reader_layers::content::credit_overlay_refusals(fallbacks);
        guis.as_deref().map_err(invalid)
    }

    pub fn presentation_localisation(&self) -> io::Result<Arc<Localisation>> {
        let layers = &self.content.layers;
        if !layers.presentation().shows_visual_mods() {
            return Ok(Arc::clone(&self.localisation));
        }
        let (localisation, fallbacks) = self.presentation_localisation.current().get_or_init(|| {
            let (localisation, fallbacks) =
                content_reader_layers::content::observe_overlay_refusals(|| {
                    layers.artwork("localisation", |stack| {
                        use content_reader_localisation::localisation::{read, read_shared};
                        read_shared(stack, &self.localisation.language, read)
                    })
                });
            (
                localisation.map_err(|error| error.to_string()),
                fallbacks,
            )
        });
        content_reader_layers::content::credit_overlay_refusals(fallbacks);
        localisation.clone().map_err(invalid)
    }


    pub fn war_names(&self) -> Result<&content_reader_wargoals::wargoals::Names, String> {
        self.war_names
            .get_or_init(|| {
                #[cfg(feature = "test-support")]
                self.content_loads
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                content_reader_wargoals::wargoals::read_names(&self.content.layers)
                    .map_err(|e| e.to_string())
            })
            .as_ref()
            .map_err(Clone::clone)
    }
    pub fn from_content(
        content: Arc<ResolvedContent>,
        presentation: Presentation,
        localisation: Arc<Localisation>,
        verification: Vec<String>,
        warnings: Vec<String>,
        recorded_language: String,
        gui_decode: Result<content_reader_image::native::Decode, String>,
    ) -> io::Result<Self> {
        let sprites = content
            .layers
            .artwork("interface sprites", content_reader_gfx::gfx::read)?;
        Ok(Self::from_parts(
            content,
            presentation,
            localisation,
            sprites,
            verification,
            warnings,
            recorded_language,
            gui_decode,
            None,
        ))
    }

    pub fn from_parts(
        content: Arc<ResolvedContent>,
        presentation: Presentation,
        localisation: Arc<Localisation>,
        sprites: SpriteSet,
        verification: Vec<String>,
        mut warnings: Vec<String>,
        recorded_language: String,
        gui_decode: Result<content_reader_image::native::Decode, String>,
        effect_describer: Option<EffectDescriberFactory>,
    ) -> Self {
        for (label, count) in [
            ("logged localisation diagnostics", localisation.logged.len()),
            ("refused localisation forms", localisation.refused.len()),
            ("duplicate localisation keys", localisation.duplicates.len()),
        ] {
            if count > 0 {
                warnings.push(format!("Recorded content contains {count} {label}."));
            }
        }
        if !sprites.refused.is_empty() {
            warnings.push(format!(
                "Recorded content contains {} refusals in its interface files: {}.",
                sprites.refused.len(),
                sprites.refused.join("; ")
            ));
        }
        Self {
            defines: content.layers.derived(),
            content,
            presentation,
            localisation,
            sprites,
            guis: Default::default(),
            presentation_localisation: Default::default(),
            gui_decode,
            verification,
            warnings,
            recorded_language,
            refused: Mutex::default(),
            findings: None,
            effect_describer,
            scripted: Once::new(),
            events: Default::default(),
            war_names: Once::new(),
            state_content: Arc::new(Once::new()),
            recorded: Once::new(),
            #[cfg(feature = "test-support")]
            content_loads: Default::default(),
        }
    }



    pub fn localised_with(
        &self,
        key: &str,
        arguments: &[(&str, Argument<'_>)],
        view: View,
    ) -> Option<String> {
        self.localised_for(key, arguments, view, Kind::Unsupported, None)
    }


    fn localised_for(
        &self,
        key: &str,
        arguments: &[(&str, Argument<'_>)],
        view: View,
        country_kind: Kind,
        refusals: Option<&Mutex<Refusals>>,
    ) -> Option<String> {
        self.localised_or_why_for(key, arguments, view, country_kind, refusals)
            .ok()
    }


    fn localised_or_why_for(
        &self,
        key: &str,
        arguments: &[(&str, Argument<'_>)],
        view: View,
        country_kind: Kind,
        refusals: Option<&Mutex<Refusals>>,
    ) -> Result<String, String> {
        if !self.has_presentation_key(key) {
            let key = key.split('\0').next().unwrap_or_default();
            if let Some(refusals) = refusals {
                refusals
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .note(
                        format!("localisation {key} is missing; title is unavailable"),
                        key,
                    );
            }
            return Err(format!("localisation {key} is missing"));
        }
        let (text, findings) =
            localised_with_reason(&self.localisation, key, arguments, view, country_kind);
        for finding in findings {
            self.note(finding);
        }
        text.map_err(|finding| {
            if let Some(refusals) = refusals {
                refusals
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .note(&finding.message, &finding.subject);
            }
            let message = finding.message.clone();
            self.refuse_finding(*finding);
            message
        })
    }

    pub fn has_presentation_key(&self, key: &str) -> bool {
        let key = key.split('\0').next().unwrap_or_default();
        if key.is_empty() || self.localisation.get(key).is_some() {
            return true;
        }
        self.note(Finding::new(
            Kind::Content,
            key,
            format!("localisation {key} is missing; title is unavailable"),
        ));
        false
    }

    pub fn localised(&self, key: &str, view: View) -> Option<String> {
        self.localised_with(key, &[], view)
    }

    pub fn event_index(&self) -> &content_reader_events::events::LazyEvents {
        self.events.get_or_init(|| {
            content_reader_events::events::LazyEvents::from_content(Arc::clone(&self.content))
        })
    }

    pub fn scripted_content(&self) -> Result<&crate::scripted_text::ScriptedContent, String> {
        used(Reader::Scripted);
        self.scripted
            .get_or_init(|| {
                #[cfg(feature = "test-support")]
                self.content_loads
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                crate::scripted_text::ScriptedContent::read(
                    Arc::clone(&self.content),
                    self.recorded_language.clone(),
                )
                .map(|mut scripted| {
                    scripted.state_content = Arc::clone(&self.state_content);
                    match self.effect_describer {
                        Some(factory) => scripted.with_effect_describer(factory),
                        None => scripted,
                    }
                })
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    pub fn defines(&self) -> Result<&Defines, String> {
        self.read_defines().map_err(|why| why.to_string())
    }

    pub fn read_defines(&self) -> io::Result<&Defines> {
        self.defines.read(&self.content.layers)
    }




    pub fn cached_states(&self) -> Result<&crate::scripted_text::StateContent, String> {
        used(Reader::States);
        self.state_content
            .get_or_init(|| {
                #[cfg(feature = "test-support")]
                self.content_loads
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                crate::scripted_text::read_state_content(&self.content.layers)
                    .map_err(|error| error.to_string())
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    #[cfg(feature = "test-support")]
    pub fn content_loads(&self) -> usize {
        self.content_loads
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn refuse(&self, reason: &str, identity: &str) {
        self.refuse_finding(Finding::new(Kind::Refused, identity, reason));
    }


    pub fn refuse_finding(&self, finding: Finding) {
        note_own(&finding.message, &finding.subject);
        if isolated() {
            return;
        }
        self.refused
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .note(&finding.message, &finding.subject);
        self.note(finding);
    }

    pub fn refusal_lines(&self) -> Vec<String> {
        self.refusal_entries()
            .into_iter()
            .map(|(line, _)| line)
            .collect()
    }

    pub fn refusal_entries(&self) -> Vec<(String, Option<usize>)> {
        let texts = |refused: &Refusals| -> Vec<(String, Option<usize>)> {
            refused
                .counted_diagnostic_lines("texts are not shown")
                .into_iter()
                .map(|(line, count)| (line, Some(count)))
                .collect()
        };
        let mut lines = reporting(|own| texts(&own.texts)).unwrap_or_else(|| {
            read_shared();
            texts(
                &self
                    .refused
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()),
            )
        });
        lines.extend(
            self.reader_warning_lines()
                .into_iter()
                .map(|line| (line, None)),
        );
        lines
    }

    pub fn reader_warning_lines(&self) -> Vec<String> {
        if let Some(readers) = reporting(|own| own.readers.clone()) {
            return self.used_reader_warning_lines(&readers);
        }
        read_shared();
        let mut lines = Vec::new();
        let environment_warnings = if let Some(Ok(scripted)) = self.scripted.get() {
            if let Some(names) = scripted.loaded_names() {
                lines.extend(
                    names
                        .warnings
                        .iter()
                        .map(|(_, message)| message.clone()),
                );
            }
            let environment_warnings = scripted
                .environment
                .get()
                .and_then(|environment| environment.as_ref().ok())
                .map_or(&[][..], |environment| environment.warnings());
            lines.extend(environment_warnings.iter().cloned());
            environment_warnings
        } else {
            &[]
        };
        if let Some(Ok(states)) = self.state_content.get() {
            lines.extend(
                crate::scripted_text::live_state_warnings(&states.warnings)
                    .filter(|warning| {
                        !environment_warnings
                            .iter()
                            .any(|line| line.as_str() == *warning)
                    })
                    .map(str::to_owned),
            );
        }
        lines.extend(self.content.layers.faction_template_diagnostics());
        diagnostics::current().append_to(&mut lines);
        lines
    }

    fn used_reader_warning_lines(&self, readers: &BTreeSet<Reader>) -> Vec<String> {
        let mut lines = Vec::new();
        if readers.contains(&Reader::Scripted)
            && let Ok(scripted) = self.scripted_content()
            && let Ok(names) = scripted.names()
        {
            lines.extend(
                names
                    .warnings
                    .iter()
                    .map(|(_, message)| message.clone()),
            );
        }
        if readers.contains(&Reader::States)
            && let Ok(states) = self.cached_states()
        {
            lines.extend(
                crate::scripted_text::live_state_warnings(&states.warnings).map(str::to_owned),
            );
        }
        if readers.contains(&Reader::FactionTemplates) {
            let _ = self.content.layers.faction_templates();
            lines.extend(self.content.layers.faction_template_diagnostics());
        }
        lines
    }

    pub fn note(&self, finding: Finding) {
        if let Some(findings) = &self.findings {
            findings
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(finding);
        }
    }


}

pub fn read_texture(layers: &ResolvedLayers, path: &str, decode: Decode) -> io::Result<Rgba8Image> {
    gui_texture(layers, path.as_bytes(), decode)
}



pub fn gui_texture(layers: &ResolvedLayers, name: &[u8], decode: Decode) -> io::Result<Rgba8Image> {
    layers.artwork(
        &format!("texture {}", String::from_utf8_lossy(name)),
        |stack| stack_gui_texture(stack, name, decode),
    )
}

fn stack_gui_texture(
    layers: &ResolvedLayers,
    name: &[u8],
    decode: Decode,
) -> io::Result<Rgba8Image> {
    let texture = resources::stack_texture(layers, name, decode)?.map_err(|why| {
        let extra = if why.native_failure() {
            "; the game draws no texture either"
        } else {
            ""
        };
        invalid(format!(
            "GUI texture {} is unavailable: {why}{extra}",
            String::from_utf8_lossy(name)
        ))
    })?;
    content_reader_image::rgba::dds_base(texture.image)
}


pub fn image_frame_png(
    image: &Rgba8Image,
    frames: u32,
    frame: u32,
    max_edge: u32,
) -> io::Result<String> {
    if frames == 0 || frame >= frames {
        return Err(invalid("Invalid sprite frames"));
    }
    let plain = Plain {
        frames: frames
            .try_into()
            .map_err(|_| invalid("Invalid sprite frames"))?,
        ..Plain::default()
    };
    png_url(&native_frame(image, &plain, frame, max_edge)?)
}

pub fn sprite_frame_png(
    layers: &ResolvedLayers,
    sprite: &content_reader_gfx::gfx::SpriteType,
    decode: Decode,
    frame: u32,
    max_edge: u32,
) -> io::Result<String> {
    let render = || {
        sprite_artwork(layers, sprite, |stack, sprite| {
            render_sprite_frame_png(stack, sprite, decode, frame, max_edge)
        })
    };
    if !strip_frame(sprite, frame) {
        return SpriteImages::unkept(render);
    }
    let cache = layers.presentation().derived::<SpriteImages>();
    cache.get(sprite_image_key(sprite, decode, frame, max_edge), render)
}


fn strip_frame(sprite: &content_reader_gfx::gfx::SpriteType, frame: u32) -> bool {
    use content_reader_gui::gui::native::sprites::SpriteKind;
    match &sprite.facts.kind {
        SpriteKind::Plain(plain) | SpriteKind::FrameAnimated { plain, .. } => {
            frame < plain.frames.max(0) as u32
        }
        _ => frame == 0,
    }
}

pub fn sprite_artwork<T>(
    layers: &ResolvedLayers,
    sprite: &content_reader_gfx::gfx::SpriteType,
    mut render: impl FnMut(&ResolvedLayers, &content_reader_gfx::gfx::SpriteType) -> io::Result<T>,
) -> io::Result<T> {
    let shown = layers.presentation().shows_visual_mods();
    layers.artwork(&format!("sprite {}", sprite.name), |stack| {
        if !shown || stack.shows_visual_mods() {
            return render(stack, sprite);
        }
        let recorded = recorded_sprites(stack);
        let own = (*recorded)
            .as_ref()
            .map_err(|why| invalid(why.clone()))?
            .find(&sprite.name)
            .map_err(invalid)?
            .ok_or_else(|| invalid(format!("the recording declares no sprite {}", sprite.name)))?;
        render(stack, own)
    })
}

pub fn recorded_sprites(layers: &ResolvedLayers) -> Arc<Result<SpriteSet, String>> {
    #[derive(Default)]
    struct Recorded(Once<Arc<Result<SpriteSet, String>>>);
    Arc::clone(layers.derived::<Recorded>().0.get_or_init(|| {
        Arc::new(content_reader_gfx::gfx::read(layers).map_err(|error| error.to_string()))
    }))
}

pub fn sprite_image_key(
    sprite: &content_reader_gfx::gfx::SpriteType,
    decode: Decode,
    frame: u32,
    max_edge: u32,
) -> String {
    format!(
        "{:?}/{:?}/{:?}/{frame}/{max_edge}/{:?}",
        sprite.name,
        sprite.facts,
        decode,
        content_reader_layers::content::artwork_mode()
    )
}



type ImageEntry = Once<(Result<String, String>, BTreeSet<String>)>;

#[derive(Default)]
pub struct SpriteImages {
    entries: Mutex<BTreeMap<String, Arc<ImageEntry>>>,
}

impl SpriteImages {
    pub fn contains(&self, key: &str) -> bool {
        self.entries
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .contains_key(key)
    }

    fn get(&self, key: String, render: impl FnOnce() -> io::Result<String>) -> io::Result<String> {
        let slot = Arc::clone(
            self.entries
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .entry(key)
                .or_default(),
        );
        let (result, fallbacks) = slot.get_or_init(|| {
            let (result, fallbacks) = content_reader_layers::content::observe_overlay_refusals(render);
            (result.map_err(|error| error.to_string()), fallbacks)
        });
        content_reader_layers::content::credit_overlay_refusals(fallbacks);
        result.clone().map_err(invalid)
    }

    fn unkept(render: impl FnOnce() -> io::Result<String>) -> io::Result<String> {
        let (result, fallbacks) = content_reader_layers::content::observe_overlay_refusals(render);
        content_reader_layers::content::credit_overlay_refusals(&fallbacks);
        result.map_err(|error| invalid(error.to_string()))
    }
}

fn render_sprite_frame_png(
    layers: &ResolvedLayers,
    sprite: &content_reader_gfx::gfx::SpriteType,
    decode: Decode,
    frame: u32,
    max_edge: u32,
) -> io::Result<String> {
    use content_reader_gui::gui::native::sprites::SpriteKind;
    let (plain, animated) = match &sprite.facts.kind {
        SpriteKind::Plain(plain) => (plain, None),
        SpriteKind::FrameAnimated { plain, animation } => (plain, Some(animation)),
        _ => {
            return Err(invalid(format!(
                "sprite {}: {} needs native sprite rendering",
                sprite.name,
                sprite.facts.kind.keyword()
            )));
        }
    };
    sprite::frame(layers, plain, animated, decode, frame, max_edge)
        .and_then(|image| png_url(&image))
        .map_err(|error| invalid(format!("sprite {}: {error}", sprite.name)))
}

mod shield;
mod sprite;
pub use shield::MaskedShield;

fn native_frame(
    image: &Rgba8Image,
    plain: &Plain,
    frame: u32,
    max_edge: u32,
) -> io::Result<Rgba8Image> {
    debug_assert!(frame < plain.frames.max(0) as u32);
    let texture = [image.width, image.height];
    let size = resources::frame_extent(plain, texture);
    let pitch = resources::frame_geometry(plain, texture);
    if max_edge == 0 || size.iter().any(|edge| *edge <= 0) {
        return Err(invalid(
            "Invalid sprite frames: the queried frame has no pixels",
        ));
    }
    let offset = if plain.frame_direction_y() {
        [0.0, frame as f32 * pitch[1]]
    } else {
        [frame as f32 * pitch[0], 0.0]
    };
    let size = size.map(|edge| edge as u32);
    let scale = (f64::from(size[0].max(size[1])) / f64::from(max_edge)).max(1.0);
    let width = (f64::from(size[0]) / scale).round().max(1.0) as u32;
    let height = (f64::from(size[1]) / scale).round().max(1.0) as u32;
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let px = (offset[0] + (x as f32 + 0.5) * pitch[0] / width as f32) as u32;
            let py = (offset[1] + (y as f32 + 0.5) * pitch[1] / height as f32) as u32;
            let at =
                ((py.min(image.height - 1) * image.width + px.min(image.width - 1)) * 4) as usize;
            pixels.extend_from_slice(&image.pixels[at..at + 4]);
        }
    }
    Ok(Rgba8Image {
        width,
        height,
        pixels,
    })
}

#[cfg(feature = "test-support")]
pub mod texture_tests;

#[cfg(feature = "test-support")]
pub mod tests {
    use super::*;
    pub use dashboard_core::test_fixtures::game;
    pub mod script_game;

    pub fn loaded(yml: &str) -> Localisation {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "hoi4_dashboard_localisation_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&root);
        let _folder = Folder(root.clone());
        let file = root.join("localisation/test_l_english.yml");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, format!("\u{feff}{yml}")).unwrap();
        let layers = ResolvedLayers::from_folders(&[(&root, &[][..])]).unwrap();
        content_reader_localisation::localisation::read(&layers, "english").unwrap()
    }


    pub struct Folder(pub std::path::PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn write_folder(files: &[(&str, &str)]) -> (ResolvedLayers, Folder) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "hoi4_dashboard_catalogue_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&root);
        let folder = Folder(root.clone());
        std::fs::create_dir_all(&root).unwrap();
        if files.iter().any(|(path, _)| path.ends_with(".gfx")) {
            super::texture_tests::write_sprite_program(&root);
        }
        for (path, text) in files {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, text).unwrap();
        }
        let layers = ResolvedLayers::from_folders(&[(&root, &[][..])]).unwrap();
        (layers, folder)
    }

    pub fn folder_catalogue(files: &[(&str, &str)]) -> (Catalogue, Folder) {
        let (layers, folder) = write_folder(files);
        (layers_catalogue(layers), folder)
    }


    pub fn with_effect_describer(
        mut catalogue: Catalogue,
        factory: EffectDescriberFactory,
    ) -> Catalogue {
        assert!(catalogue.scripted.peek().is_none());
        catalogue.effect_describer = Some(factory);
        catalogue
    }

    pub fn layers_catalogue(layers: ResolvedLayers) -> Catalogue {
        if engine_executable::executable_tables::current().is_none() {
            game::enter();
        }
        layers_catalogue_without_tables(layers)
    }

    fn layers_catalogue_without_tables(layers: ResolvedLayers) -> Catalogue {
        let localisation = content_reader_localisation::localisation::read(&layers, "english").unwrap();
        let sprites = content_reader_gfx::gfx::read(&layers).unwrap();
        Catalogue {
            defines: layers.derived(),
            content: Arc::new(ResolvedContent {
                layers,
                stats: Default::default(),
                changed: Vec::new(),
                notes: Vec::new(),
            }),
            presentation: Presentation::default(),
            localisation: Arc::new(localisation),
            sprites,
            guis: Default::default(),
            presentation_localisation: Default::default(),
            gui_decode: Ok(Default::default()),
            verification: Vec::new(),
            warnings: Vec::new(),
            recorded_language: "english".into(),
            refused: Mutex::default(),
            findings: None,
            effect_describer: None,
            scripted: Once::new(),
            events: Default::default(),
            war_names: Once::new(),
            state_content: Arc::new(Once::new()),
            recorded: Once::new(),
            content_loads: Default::default(),
        }
    }
}

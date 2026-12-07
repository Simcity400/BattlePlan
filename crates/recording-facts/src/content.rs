use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use content_reader_events::events::LazyEvents;
use content_reader_layers::ResolvedLayers;
use content_reader_layers::content::facts::{Pack, PackSource};
use content_reader_layers::content::{ResolveOptions, ResolvedContent, playback};
use content_reader_politics::ideas::{CharacterCatalogue, IdeaCatalogue};
use content_reader_politics::names::NameLists;
use content_reader_localisation::localisation::{self, Localisation};
use dataset::army::Groups;
use dataset::Names;
use engine_executable::executable_tables::{self, Tables};
use replay_data::identity::Identity;

use crate::definitions::{Holder, Politics};

struct Opened {
    content: Arc<ResolvedContent>,
    tables: Option<Tables>,
}

pub struct Scripting<'a> {
    pub content: Arc<ResolvedContent>,
    pub localisation: &'a Localisation,
    pub tables: Option<Tables>,
    pub language: &'a str,
}

pub(crate) struct Content {
    pack: Arc<Vec<u8>>,
    identity: Identity,
    opened: OnceLock<Result<Opened, String>>,
    localisation: OnceLock<Result<Arc<Localisation>, String>>,
    politics: OnceLock<Result<(Arc<IdeaCatalogue>, Arc<CharacterCatalogue>, NameLists), String>>,
    stack: OnceLock<Result<Arc<crate::RecordedStack>, String>>,
    events: OnceLock<LazyEvents>,
}

impl Content {
    pub(crate) fn new(pack: Arc<Vec<u8>>, identity: Identity) -> Self {
        Self { pack, identity, opened: OnceLock::new(), localisation: OnceLock::new(), politics: OnceLock::new(), stack: OnceLock::new(), events: OnceLock::new() }
    }

    fn opened(&self) -> Result<&Opened, String> {
        self.opened
            .get_or_init(|| {
                let source: Arc<dyn PackSource> = Arc::clone(&self.pack) as Arc<dyn PackSource>;
                let pack = Pack::open(source, 0, self.pack.len() as u64).map_err(|error| format!("the recording's game facts cannot be read: {error}"))?;
                if let Some(why) = pack.binding_differs(&self.identity) {
                    return Err(why);
                }
                let tables = pack.tables().ok();
                let options = ResolveOptions { game_dir: PathBuf::new(), user_dir: PathBuf::new(), cache_dir: PathBuf::new() };
                let content = playback(&self.identity, Ok(Arc::new(pack)), &options).map_err(|error| format!("The recording's content stack is unreadable: {error}"))?;
                Ok(Opened { content: Arc::new(content), tables })
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    pub(crate) fn language(&self) -> &str {
        let language = &self.identity.language;
        language.strip_prefix("l_").unwrap_or(language)
    }

    pub(crate) fn pack(&self) -> &[u8] {
        &self.pack
    }

    fn localised(&self) -> &Result<Arc<Localisation>, String> {
        self.localisation.get_or_init(|| {
            let opened = self.opened()?;
            executable_tables::scope(opened.tables, || {
                localisation::read_shared(&opened.content.layers, self.language(), |layers, language| localisation::read(layers, language).and_then(Localisation::packed))
            })
            .map_err(|error| format!("The recording's localisation is unreadable: {error}"))
        })
    }

    pub(crate) fn scripting(&self) -> Result<Scripting<'_>, String> {
        let opened = self.opened()?;
        let localisation = self.localised().as_deref().map_err(Clone::clone)?;
        Ok(Scripting { content: Arc::clone(&opened.content), localisation, tables: opened.tables, language: self.language() })
    }

    pub(crate) fn stack(&self) -> Result<Arc<crate::RecordedStack>, String> {
        self.stack
            .get_or_init(|| {
                let opened = self.opened()?;
                let localisation = self.localised().clone()?;
                Ok(Arc::new(crate::RecordedStack::new(Arc::clone(&opened.content), localisation, self.language().to_owned(), opened.tables)))
            })
            .clone()
    }

    pub(crate) fn names(&self) -> Names {
        match self.localised() {
            Ok(localisation) => crate::names::recorded(Arc::clone(localisation)),
            Err(error) => Names::unavailable(format!("Content names are unavailable from the recording's own facts: {error}")),
        }
    }

    pub(crate) fn groups(&self) -> Groups {
        let Ok(opened) = self.opened() else { return Groups::default() };
        let localisation = self.localised().as_deref().ok();
        executable_tables::scope(opened.tables, || {
            let units = content_reader_key_names::unit_leader::sub_units(&opened.content.layers).ok();
            crate::groups::groups(units.as_ref(), localisation.as_deref())
        })
    }
}

impl Holder for Content {
    fn layers(&self) -> Result<&ResolvedLayers, String> {
        Ok(&self.opened()?.content.layers)
    }

    fn tables(&self) -> Option<Tables> {
        self.opened().ok().and_then(|opened| opened.tables)
    }

    fn localisation(&self) -> Result<&Localisation, String> {
        self.localised().as_deref().map_err(Clone::clone)
    }

    fn politics(&self) -> Result<Politics<'_>, String> {
        let (ideas, characters, names) = self
            .politics
            .get_or_init(|| {
                let opened = self.opened()?;
                let layers = &opened.content.layers;
                executable_tables::scope(opened.tables, || {
                    crate::definitions::registries().map_err(std::io::Error::other)?;
                    let defines = content_reader_defines::defines::for_layers(layers)?;
                    let officers = crate::definitions::officers(&defines)?;
                    let ideas = content_reader_politics::ideas::catalogue(layers, &officers)?;
                    let characters = content_reader_politics::ideas::characters(layers, &officers)?;
                    let names = content_reader_politics::names::read(layers)?;
                    std::io::Result::Ok((ideas, characters, names))
                })
                .map_err(|error| format!("The recording's politics content is unreadable: {error}"))
            })
            .as_ref()
            .map_err(Clone::clone)?;
        Ok(Politics { ideas: &ideas.ideas, characters: &characters.characters, names })
    }

    fn events(&self) -> Result<&LazyEvents, String> {
        let opened = self.opened()?;
        Ok(self.events.get_or_init(|| LazyEvents::from_content(Arc::clone(&opened.content))))
    }
}

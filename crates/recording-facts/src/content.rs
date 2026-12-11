use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};

use content_reader_events::events::LazyEvents;
use content_reader_layers::ResolvedLayers;
use content_reader_layers::content::facts::{Pack, PackSource};
use content_reader_layers::content::{Loading, ResolveOptions, ResolvedContent, playback_shared};
use content_reader_politics::ideas::{CharacterCatalogue, IdeaCatalogue, IdeaContent, IdeaTags};
use content_reader_politics::names::NameLists;
use content_reader_localisation::localisation::{self, Localisation};
use dataset::army::Groups;
use dataset::Names;
use engine_executable::executable_tables::{self, Tables};
use recording::FactSlice;
use replay_data::identity::Identity;

use crate::definitions::{HeldLayers, HeldTags, Holder};

pub(crate) struct SlicePackSource(pub(crate) FactSlice);

impl PackSource for SlicePackSource {
    fn read_at(&self, offset: u64, out: &mut [u8]) -> std::io::Result<()> {
        self.0.read_at(offset, out)
    }

    fn release(&self) {
        self.0.release();
    }
}

struct Opened {
    content: Arc<ResolvedContent>,
    tables: Option<Tables>,
}

struct CacheHold {
    hold: bool,
    initialized: bool,
    loading: Option<Loading>,
}

pub struct Scripting {
    pub content: Arc<ResolvedContent>,
    pub localisation: Arc<Localisation>,
    pub tables: Option<Tables>,
    pub language: String,
}

fn cached<T: Clone>(slot: &RwLock<Option<T>>, init: impl FnOnce() -> T) -> T {
    if let Some(held) = slot.read().unwrap_or_else(PoisonError::into_inner).as_ref() {
        return held.clone();
    }
    let built = init();
    let mut guard = slot.write().unwrap_or_else(PoisonError::into_inner);
    guard.get_or_insert(built).clone()
}

pub(crate) struct Content {
    pack: FactSlice,
    pack_digest: OnceLock<[u8; 32]>,
    identity: Identity,
    cache_hold: Mutex<CacheHold>,
    holding: AtomicBool,
    opened: RwLock<Option<Result<Arc<Opened>, String>>>,
    localisation: RwLock<Option<Result<Arc<Localisation>, String>>>,
    idea_tags: RwLock<Option<Result<Arc<IdeaTags>, String>>>,
    ideas: RwLock<Option<Result<Arc<IdeaCatalogue>, String>>>,
    characters: RwLock<Option<Result<Arc<CharacterCatalogue>, String>>>,
    names: RwLock<Option<Result<Arc<NameLists>, String>>>,
    stack: RwLock<Option<Result<Arc<crate::RecordedStack>, String>>>,
    events: RwLock<Option<Arc<LazyEvents>>>,
}

impl Content {
    pub(crate) fn new(pack: FactSlice, identity: Identity) -> Self {
        Self {
            pack,
            pack_digest: OnceLock::new(),
            identity,
            cache_hold: Mutex::new(CacheHold { hold: false, initialized: false, loading: None }),
            holding: AtomicBool::new(false),
            opened: RwLock::new(None),
            localisation: RwLock::new(None),
            idea_tags: RwLock::new(None),
            ideas: RwLock::new(None),
            characters: RwLock::new(None),
            names: RwLock::new(None),
            stack: RwLock::new(None),
            events: RwLock::new(None),
        }
    }

    pub(crate) fn shed_caches(&self) {
        let loading = {
            let mut state = self.cache_hold.lock().unwrap_or_else(PoisonError::into_inner);
            state.initialized = false;
            let loading = state.loading.take();
            self.holding.store(false, Ordering::Release);
            loading
        };
        if let Some(loading) = loading {
            loading.finish();
        }
        *self.events.write().unwrap_or_else(PoisonError::into_inner) = None;
        *self.stack.write().unwrap_or_else(PoisonError::into_inner) = None;
        *self.names.write().unwrap_or_else(PoisonError::into_inner) = None;
        *self.characters.write().unwrap_or_else(PoisonError::into_inner) = None;
        *self.ideas.write().unwrap_or_else(PoisonError::into_inner) = None;
        *self.idea_tags.write().unwrap_or_else(PoisonError::into_inner) = None;
        *self.localisation.write().unwrap_or_else(PoisonError::into_inner) = None;
        *self.opened.write().unwrap_or_else(PoisonError::into_inner) = None;
        self.pack.release();
    }

    pub(crate) fn shed_heavy_caches(&self) {
        if self.ideas.read().unwrap_or_else(PoisonError::into_inner).is_some() {
            *self.ideas.write().unwrap_or_else(PoisonError::into_inner) = None;
        }
        if self.characters.read().unwrap_or_else(PoisonError::into_inner).is_some() {
            *self.characters.write().unwrap_or_else(PoisonError::into_inner) = None;
        }
        if self.names.read().unwrap_or_else(PoisonError::into_inner).is_some() {
            *self.names.write().unwrap_or_else(PoisonError::into_inner) = None;
        }
        if self.events.read().unwrap_or_else(PoisonError::into_inner).is_some() {
            *self.events.write().unwrap_or_else(PoisonError::into_inner) = None;
        }
        if self.stack.read().unwrap_or_else(PoisonError::into_inner).is_some() {
            *self.stack.write().unwrap_or_else(PoisonError::into_inner) = None;
        }
    }

    fn opened(&self) -> Result<Arc<Opened>, String> {
        let opened = cached(&self.opened, || {
            let key = self.pack.identity_key();
            let length = self.pack.len();
            let source: Arc<dyn PackSource> = Arc::new(SlicePackSource(self.pack.clone()));
            let pack = Pack::open_shared(key, source, 0, length).map_err(|error| format!("the recording's game facts cannot be read: {error}"))?;
            if let Some(why) = pack.binding_differs(&self.identity) {
                return Err(why);
            }
            let tables = pack.tables().ok();
            let options = ResolveOptions { game_dir: PathBuf::new(), user_dir: PathBuf::new(), cache_dir: PathBuf::new() };
            let content = playback_shared(&self.identity, Ok(pack), &options).map_err(|error| format!("The recording's content stack is unreadable: {error}"))?;
            Ok(Arc::new(Opened { content, tables }))
        })?;
        let should_release = {
            let mut state = self.cache_hold.lock().unwrap_or_else(PoisonError::into_inner);
            if state.initialized {
                false
            } else {
                state.initialized = true;
                if state.hold {
                    if state.loading.is_none() {
                        state.loading = Some(opened.content.layers.loading());
                        self.holding.store(true, Ordering::Release);
                    }
                    false
                } else {
                    true
                }
            }
        };
        if should_release {
            opened.content.layers.release_caches();
            self.pack.release();
        }
        Ok(opened)
    }

    pub(crate) fn language(&self) -> &str {
        let language = &self.identity.language;
        language.strip_prefix("l_").unwrap_or(language)
    }

    pub(crate) fn pack_digest(&self) -> [u8; 32] {
        *self.pack_digest.get_or_init(|| {
            let mut hasher = blake3::Hasher::new();
            let total = self.pack.len();
            let mut buf = vec![0u8; (total as usize).min(64 << 10)];
            let mut at = 0u64;
            while at < total {
                let take = ((total - at) as usize).min(buf.len());
                if self.pack.read_at(at, &mut buf[..take]).is_err() {
                    break;
                }
                hasher.update(&buf[..take]);
                at += take as u64;
            }
            self.pack.release();
            *hasher.finalize().as_bytes()
        })
    }

    fn localised(&self) -> Result<Arc<Localisation>, String> {
        cached(&self.localisation, || {
            let opened = self.opened()?;
            let result = executable_tables::scope(opened.tables, || {
                localisation::read_shared(&opened.content.layers, self.language(), |layers, language| localisation::read(layers, language).and_then(Localisation::packed))
            })
            .map_err(|error| format!("The recording's localisation is unreadable: {error}"));
            self.release_if_unheld(&opened.content.layers);
            result
        })
    }

    pub(crate) fn scripting(&self) -> Result<Scripting, String> {
        let opened = self.opened()?;
        let localisation = self.localised()?;
        Ok(Scripting { content: Arc::clone(&opened.content), localisation, tables: opened.tables, language: self.language().to_owned() })
    }

    pub(crate) fn stack(&self) -> Result<Arc<crate::RecordedStack>, String> {
        cached(&self.stack, || {
            let opened = self.opened()?;
            let localisation = self.localised()?;
            Ok(Arc::new(crate::RecordedStack::new(Arc::clone(&opened.content), localisation, self.language().to_owned(), opened.tables)))
        })
    }

    pub(crate) fn names(&self) -> Names {
        match self.localised() {
            Ok(localisation) => crate::names::recorded(localisation),
            Err(error) => Names::unavailable(format!("Content names are unavailable from the recording's own facts: {error}")),
        }
    }

    pub(crate) fn groups(&self) -> Groups {
        let Ok(opened) = self.opened() else { return Groups::default() };
        let localisation = self.localised().ok();
        let groups = executable_tables::scope(opened.tables, || {
            let units = content_reader_key_names::unit_leader::sub_units(&opened.content.layers).ok();
            crate::groups::groups(units.as_ref(), localisation.as_deref())
        });
        self.release_if_unheld(&opened.content.layers);
        groups
    }

    fn release_if_unheld(&self, layers: &ResolvedLayers) {
        if !self.cache_hold.lock().unwrap_or_else(PoisonError::into_inner).hold {
            layers.release_caches();
            self.pack.release();
        }
    }

    pub(crate) fn hold_caches(&self) {
        let mut state = self.cache_hold.lock().unwrap_or_else(PoisonError::into_inner);
        state.hold = true;
        if state.loading.is_none()
            && let Some(Ok(opened)) = self.opened.read().unwrap_or_else(PoisonError::into_inner).as_ref()
        {
            state.loading = Some(opened.content.layers.loading());
            self.holding.store(true, Ordering::Release);
        }
    }

    pub(crate) fn has_caches(&self) -> bool {
        self.holding.load(Ordering::Acquire)
    }

    pub(crate) fn release_caches(&self) {
        let loading = {
            let mut state = self.cache_hold.lock().unwrap_or_else(PoisonError::into_inner);
            state.hold = false;
            let loading = state.loading.take();
            self.holding.store(false, Ordering::Release);
            loading
        };
        if let Some(loading) = loading {
            loading.finish();
        }
        if let Some(Ok(opened)) = self.opened.read().unwrap_or_else(PoisonError::into_inner).as_ref() {
            opened.content.layers.release_caches();
        }
        self.pack.release();
    }
}

impl Holder for Content {
    fn layers(&self) -> Result<HeldLayers, String> {
        Ok(HeldLayers::Content(Arc::clone(&self.opened()?.content)))
    }

    fn tables(&self) -> Option<Tables> {
        self.opened().ok().and_then(|opened| opened.tables)
    }

    fn localisation(&self) -> Result<Arc<Localisation>, String> {
        self.localised()
    }

    fn idea_tags(&self) -> Result<HeldTags, String> {
        if let Some(Ok(ideas)) = self.ideas.read().unwrap_or_else(PoisonError::into_inner).as_ref() {
            return Ok(HeldTags::FromIdeas(Arc::clone(&ideas.ideas)));
        }
        let tags = cached(&self.idea_tags, || {
            let opened = self.opened()?;
            let layers = &opened.content.layers;
            let result = executable_tables::scope(opened.tables, || {
                crate::definitions::registries().map_err(std::io::Error::other)?;
                content_reader_politics::ideas::read_tags(layers).map(Arc::new)
            })
            .map_err(|error| format!("The recording's politics content is unreadable: {error}"));
            self.release_if_unheld(layers);
            result
        })?;
        Ok(HeldTags::Direct(tags))
    }

    fn ideas(&self) -> Result<Arc<IdeaContent>, String> {
        let ideas = cached(&self.ideas, || {
            let opened = self.opened()?;
            let layers = &opened.content.layers;
            let result = executable_tables::scope(opened.tables, || {
                crate::definitions::registries().map_err(std::io::Error::other)?;
                let defines = content_reader_defines::defines::for_layers(layers)?;
                let officers = crate::definitions::officers(&defines)?;
                content_reader_politics::ideas::catalogue(layers, &officers)
            })
            .map_err(|error| format!("The recording's politics content is unreadable: {error}"));
            self.release_if_unheld(layers);
            result
        })?;
        Ok(Arc::clone(&ideas.ideas))
    }

    fn characters(&self) -> Result<Arc<content_reader_key_names::characters::Characters>, String> {
        let characters = cached(&self.characters, || {
            let opened = self.opened()?;
            let layers = &opened.content.layers;
            let result = executable_tables::scope(opened.tables, || {
                crate::definitions::registries().map_err(std::io::Error::other)?;
                let defines = content_reader_defines::defines::for_layers(layers)?;
                let officers = crate::definitions::officers(&defines)?;
                content_reader_politics::ideas::characters(layers, &officers)
            })
            .map_err(|error| format!("The recording's politics content is unreadable: {error}"));
            self.release_if_unheld(layers);
            result
        })?;
        Ok(Arc::clone(&characters.characters))
    }

    fn names(&self) -> Result<Arc<NameLists>, String> {
        cached(&self.names, || {
            let opened = self.opened()?;
            let layers = &opened.content.layers;
            let result = executable_tables::scope(opened.tables, || {
                crate::definitions::registries().map_err(std::io::Error::other)?;
                content_reader_politics::names::read(layers).map(Arc::new)
            })
            .map_err(|error| format!("The recording's politics content is unreadable: {error}"));
            self.release_if_unheld(layers);
            result
        })
    }

    fn events(&self) -> Result<Arc<LazyEvents>, String> {
        let opened = self.opened()?;
        Ok(cached(&self.events, || Arc::new(LazyEvents::from_content(Arc::clone(&opened.content)))))
    }

    fn release_if_unheld(&self) {
        if let Some(Ok(opened)) = self.opened.read().unwrap_or_else(PoisonError::into_inner).as_ref() {
            Content::release_if_unheld(self, &opened.content.layers);
        }
    }
}

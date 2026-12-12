use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};

use content_reader_events::events::LazyEvents;
use content_reader_key_names::characters::{self, StaticCharacters};
use content_reader_layers::ResolvedLayers;
use content_reader_layers::content::facts::{Pack, PackSource};
use content_reader_layers::content::{Loading, ResolveOptions, ResolvedContent, playback_shared};
use content_reader_politics::ideas::{CharacterCatalogue, IdeaCatalogue, IdeaContent, IdeaTags, StaticIdeas};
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

struct CacheSlot<T> {
    init: Mutex<()>,
    value: RwLock<Option<T>>,
}

impl<T> CacheSlot<T> {
    fn new() -> Self {
        Self { init: Mutex::new(()), value: RwLock::new(None) }
    }

    fn is_loaded(&self) -> bool {
        self.value.read().unwrap_or_else(PoisonError::into_inner).is_some()
    }

    fn clear(&self) {
        *self.value.write().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

impl<T: Clone> CacheSlot<T> {
    fn get_cloned(&self) -> Option<T> {
        self.value.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn set_if_empty(&self, value: T) {
        let mut guard = self.value.write().unwrap_or_else(PoisonError::into_inner);
        if guard.is_none() {
            *guard = Some(value);
        }
    }

    fn get_or_init(&self, init: impl FnOnce() -> T) -> T {
        if let Some(held) = self.value.read().unwrap_or_else(PoisonError::into_inner).as_ref() {
            return held.clone();
        }
        let _guard = self.init.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(held) = self.value.read().unwrap_or_else(PoisonError::into_inner).as_ref() {
            return held.clone();
        }
        let built = init();
        let mut guard = self.value.write().unwrap_or_else(PoisonError::into_inner);
        guard.get_or_insert(built).clone()
    }
}

pub(crate) struct Content {
    pack: FactSlice,
    pack_digest: OnceLock<[u8; 32]>,
    identity: Identity,
    cache_hold: Mutex<CacheHold>,
    holding: AtomicBool,
    opened: CacheSlot<Result<Arc<Opened>, String>>,
    localisation: CacheSlot<Result<Arc<Localisation>, String>>,
    idea_tags: CacheSlot<Result<Arc<IdeaTags>, String>>,
    ideas: CacheSlot<Result<Arc<IdeaCatalogue>, String>>,
    characters: CacheSlot<Result<Arc<CharacterCatalogue>, String>>,
    static_ideas: CacheSlot<Result<Arc<StaticIdeas>, String>>,
    static_characters: CacheSlot<Result<Arc<StaticCharacters>, String>>,
    names: CacheSlot<Result<Arc<NameLists>, String>>,
    stack: CacheSlot<Result<Arc<crate::RecordedStack>, String>>,
    events: CacheSlot<Arc<LazyEvents>>,
}

impl Content {
    pub(crate) fn new(pack: FactSlice, identity: Identity) -> Self {
        Self {
            pack,
            pack_digest: OnceLock::new(),
            identity,
            cache_hold: Mutex::new(CacheHold { hold: false, initialized: false, loading: None }),
            holding: AtomicBool::new(false),
            opened: CacheSlot::new(),
            localisation: CacheSlot::new(),
            idea_tags: CacheSlot::new(),
            ideas: CacheSlot::new(),
            characters: CacheSlot::new(),
            static_ideas: CacheSlot::new(),
            static_characters: CacheSlot::new(),
            names: CacheSlot::new(),
            stack: CacheSlot::new(),
            events: CacheSlot::new(),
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
        self.events.clear();
        self.stack.clear();
        self.characters.clear();
        self.ideas.clear();
        if let Some(Ok(opened)) = self.opened.get_cloned() {
            opened.content.layers.release_caches();
        }
        self.pack.release();
    }

    pub(crate) fn shed_heavy_caches(&self) {
        if let Some(Ok(opened)) = self.opened.get_cloned() {
            self.release_if_unheld(&opened.content.layers);
        }
        self.pack.release();
    }

    fn opened(&self) -> Result<Arc<Opened>, String> {
        let opened = self.opened.get_or_init(|| {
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
        self.localisation.get_or_init(|| {
            let opened = self.opened()?;
            let _heavy = crate::definitions::heavy_parse_lock();
            let result = executable_tables::scope(opened.tables, || {
                localisation::read_shared(&opened.content.layers, self.language(), localisation::read_packed)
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
        self.stack.get_or_init(|| {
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
            && let Some(Ok(opened)) = self.opened.get_cloned()
        {
            state.loading = Some(opened.content.layers.loading());
            self.holding.store(true, Ordering::Release);
        }
    }

    pub(crate) fn has_caches(&self) -> bool {
        self.holding.load(Ordering::Acquire)
            || self.ideas.is_loaded()
            || self.characters.is_loaded()
            || self.static_ideas.is_loaded()
            || self.static_characters.is_loaded()
            || self.names.is_loaded()
            || self.events.is_loaded()
            || self.stack.is_loaded()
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
        self.ideas.clear();
        self.characters.clear();
        self.static_ideas.clear();
        self.static_characters.clear();
        self.events.clear();
        self.names.clear();
        self.stack.clear();
        if let Some(Ok(opened)) = self.opened.get_cloned() {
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
        if let Some(Ok(ideas)) = self.static_ideas.get_cloned() {
            return Ok(HeldTags::FromStaticIdeas(ideas));
        }
        if let Some(Ok(ideas)) = self.ideas.get_cloned() {
            return Ok(HeldTags::FromIdeas(Arc::clone(&ideas.ideas)));
        }
        let tags = self.idea_tags.get_or_init(|| {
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

    fn static_ideas(&self) -> Result<Arc<StaticIdeas>, String> {
        self.static_ideas.get_or_init(|| {
            let opened = self.opened()?;
            let _heavy = crate::definitions::heavy_parse_lock();
            if let Some(existing) = self.static_ideas.get_cloned() {
                return existing;
            }
            let layers = &opened.content.layers;
            let result = executable_tables::scope(opened.tables, || {
                crate::definitions::registries().map_err(std::io::Error::other)?;
                let defines = content_reader_defines::defines::for_layers(layers)?;
                let officers = crate::definitions::officers(&defines)?;
                let (ideas, _, _) = content_reader_politics::ideas::read(layers, &officers)?;
                Ok::<_, std::io::Error>(Arc::new(ideas.to_static_lookup()))
            })
            .map_err(|error| format!("The recording's politics content is unreadable: {error}"));
            self.release_if_unheld(layers);
            result
        })
    }

    fn static_characters(&self) -> Result<Arc<StaticCharacters>, String> {
        self.static_characters.get_or_init(|| {
            let opened = self.opened()?;
            let _heavy = crate::definitions::heavy_parse_lock();
            if let Some(existing) = self.static_characters.get_cloned() {
                return existing;
            }
            let layers = &opened.content.layers;
            let result = executable_tables::scope(opened.tables, || {
                crate::definitions::registries().map_err(std::io::Error::other)?;
                let defines = content_reader_defines::defines::for_layers(layers)?;
                let officers = crate::definitions::officers(&defines)?;
                let (ideas, advisors, _) = content_reader_politics::ideas::read(layers, &officers)?;
                if self.static_ideas.get_cloned().is_none() {
                    self.static_ideas.set_if_empty(Ok(Arc::new(ideas.to_static_lookup())));
                }
                drop(ideas);
                let per_file = characters::read_files(layers)?;
                let (merged, _) = characters::merge_files(advisors, per_file);
                Ok::<_, std::io::Error>(Arc::new(merged.to_static_lookup()))
            })
            .map_err(|error| format!("The recording's politics content is unreadable: {error}"));
            self.release_if_unheld(layers);
            result
        })
    }

    fn ideas(&self) -> Result<Arc<IdeaContent>, String> {
        let ideas = self.ideas.get_or_init(|| {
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
        let characters = self.characters.get_or_init(|| {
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
        self.names.get_or_init(|| {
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
        Ok(self.events.get_or_init(|| Arc::new(LazyEvents::from_content(Arc::clone(&opened.content)))))
    }

    fn release_if_unheld(&self) {
        if let Some(Ok(opened)) = self.opened.get_cloned() {
            Content::release_if_unheld(self, &opened.content.layers);
        }
    }
}

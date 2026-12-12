use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};

use content_reader_events::events::LazyEvents;
use content_reader_layers::ResolvedLayers;
use content_reader_layers::content::facts::{Pack, PackSource};
use content_reader_layers::content::{Loading, ResolveOptions, ResolvedContent, playback_shared};
use content_reader_politics::ideas::{CharacterCatalogue, IdeaCatalogue, IdeaTags};
use content_reader_politics::names::NameLists;
use content_reader_localisation::localisation::{self, Localisation};
use dataset::army::Groups;
use dataset::Names;
use engine_executable::executable_tables::{self, Tables};
use recording::FactSlice;
use replay_data::identity::Identity;

use crate::definitions::Holder;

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

pub struct Scripting<'a> {
    pub content: Arc<ResolvedContent>,
    pub localisation: &'a Localisation,
    pub tables: Option<Tables>,
    pub language: &'a str,
}

#[derive(Default)]
struct Heavy {
    ideas: OnceLock<Result<Arc<IdeaCatalogue>, String>>,
    characters: OnceLock<Result<Arc<CharacterCatalogue>, String>>,
    names: OnceLock<Result<Arc<NameLists>, String>>,
    stack: OnceLock<Result<Arc<crate::RecordedStack>, String>>,
    events: OnceLock<Arc<LazyEvents>>,
}

impl Heavy {
    fn any_loaded(&self) -> bool {
        self.ideas.get().is_some()
            || self.characters.get().is_some()
            || self.names.get().is_some()
            || self.stack.get().is_some()
            || self.events.get().is_some()
    }
}

pub(crate) struct Content {
    pack: FactSlice,
    pack_digest: OnceLock<[u8; 32]>,
    identity: Identity,
    cache_hold: Mutex<CacheHold>,
    holding: AtomicBool,
    opened: OnceLock<Result<Opened, String>>,
    localisation: OnceLock<Result<Arc<Localisation>, String>>,
    idea_tags: OnceLock<Result<IdeaTags, String>>,
    heavy: RwLock<Arc<Heavy>>,
}

impl Content {
    pub(crate) fn new(pack: FactSlice, identity: Identity) -> Self {
        Self { pack, pack_digest: OnceLock::new(), identity, cache_hold: Mutex::new(CacheHold { hold: false, initialized: false, loading: None }), holding: AtomicBool::new(false), opened: OnceLock::new(), localisation: OnceLock::new(), idea_tags: OnceLock::new(), heavy: RwLock::new(Arc::new(Heavy::default())) }
    }

    fn heavy(&self) -> Arc<Heavy> {
        Arc::clone(&self.heavy.read().unwrap_or_else(PoisonError::into_inner))
    }

    fn opened(&self) -> Result<&Opened, String> {
        let opened = self
            .opened
            .get_or_init(|| {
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
                Ok(Opened { content, tables })
            })
            .as_ref()
            .map_err(Clone::clone)?;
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

    fn localised(&self) -> &Result<Arc<Localisation>, String> {
        self.localisation.get_or_init(|| {
            let opened = self.opened()?;
            let result = executable_tables::scope(opened.tables, || {
                localisation::read_shared(&opened.content.layers, self.language(), |layers, language| localisation::read(layers, language).and_then(Localisation::packed))
            })
            .map_err(|error| format!("The recording's localisation is unreadable: {error}"));
            self.release_if_unheld(&opened.content.layers);
            result
        })
    }

    pub(crate) fn scripting(&self) -> Result<Scripting<'_>, String> {
        let opened = self.opened()?;
        let localisation = self.localised().as_deref().map_err(Clone::clone)?;
        Ok(Scripting { content: Arc::clone(&opened.content), localisation, tables: opened.tables, language: self.language() })
    }

    pub(crate) fn stack(&self) -> Result<Arc<crate::RecordedStack>, String> {
        let heavy = self.heavy();
        heavy
            .stack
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
            && let Some(Ok(opened)) = self.opened.get()
        {
            state.loading = Some(opened.content.layers.loading());
            self.holding.store(true, Ordering::Release);
        }
    }

    pub(crate) fn has_caches(&self) -> bool {
        self.holding.load(Ordering::Acquire) || self.heavy().any_loaded()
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
        *self.heavy.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(Heavy::default());
        if let Some(Ok(opened)) = self.opened.get() {
            opened.content.layers.release_caches();
        }
        self.pack.release();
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

    fn idea_tags(&self) -> Result<&IdeaTags, String> {
        self.idea_tags
            .get_or_init(|| {
                let opened = self.opened()?;
                let layers = &opened.content.layers;
                let result = executable_tables::scope(opened.tables, || {
                    crate::definitions::registries().map_err(std::io::Error::other)?;
                    content_reader_politics::ideas::read_tags(layers)
                })
                .map_err(|error| format!("The recording's politics content is unreadable: {error}"));
                self.release_if_unheld(layers);
                result
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    fn ideas(&self) -> Result<Arc<IdeaCatalogue>, String> {
        let heavy = self.heavy();
        heavy
            .ideas
            .get_or_init(|| {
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
            })
            .clone()
    }

    fn characters(&self) -> Result<Arc<CharacterCatalogue>, String> {
        let heavy = self.heavy();
        heavy
            .characters
            .get_or_init(|| {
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
            })
            .clone()
    }

    fn names(&self) -> Result<Arc<NameLists>, String> {
        let heavy = self.heavy();
        heavy
            .names
            .get_or_init(|| {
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
            .clone()
    }

    fn events(&self) -> Result<Arc<LazyEvents>, String> {
        let opened = self.opened()?;
        let heavy = self.heavy();
        Ok(Arc::clone(heavy.events.get_or_init(|| Arc::new(LazyEvents::from_content(Arc::clone(&opened.content))))))
    }

    fn release_if_unheld(&self) {
        if let Some(Ok(opened)) = self.opened.get() {
            Content::release_if_unheld(self, &opened.content.layers);
        }
    }
}

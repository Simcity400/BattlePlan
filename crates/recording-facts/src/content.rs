use content_reader_key_names::key_name_products::shared_key_names;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};
use std::thread::JoinHandle;

use content_reader_events::events::LazyEvents;
use content_reader_key_names::characters::{self, StaticCharacters};
use content_reader_layers::ResolvedLayers;
use content_reader_layers::content::facts::{Pack, PackLayer, PackSource};
use content_reader_layers::content::{FoldersSeen, LayerRole, Loading, ResolveOptions, ResolvedContent, playback_shared};
use content_reader_politics::ideas::{CharacterCatalogue, IdeaCatalogue, IdeaContent, IdeaTags, StaticIdeas};
use content_reader_politics::names::NameLists;
use content_reader_localisation::localisation::{self, Localisation};
use dataset::army::Groups;
use dataset::Names;
use engine_executable::executable_tables::{self, Tables};
use recording::{FactSlice, Reader};
use replay_recording::identity::Identity;

use crate::definitions::{HeldLayers, HeldTags, Holder};

static CACHE_DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

pub fn set_cache_dir(dir: PathBuf) {
    *CACHE_DIR.write().unwrap_or_else(PoisonError::into_inner) = (!dir.as_os_str().is_empty()).then_some(dir);
}

fn cache_dir() -> PathBuf {
    CACHE_DIR.read().unwrap_or_else(PoisonError::into_inner).clone().unwrap_or_default()
}

pub(crate) struct SlicePackSource(pub(crate) FactSlice);

impl PackSource for SlicePackSource {
    fn read_at(&self, offset: u64, out: &mut [u8]) -> std::io::Result<()> {
        self.0.read_at(offset, out)
    }

    fn release(&self) {
        self.0.release();
    }

    fn recording(&self) -> Option<&std::path::Path> {
        self.0.recording()
    }
}

fn open_pack(slice: FactSlice) -> Result<Arc<Pack>, String> {
    let key = slice.identity_key();
    let length = slice.len();
    Pack::open_shared(key, Arc::new(SlicePackSource(slice)), 0, length)
        .map_err(|error| format!("the recording's game facts cannot be read: {error}"))
}

pub fn session_pack(reader: &Reader) -> Result<Arc<Pack>, String> {
    let (format, slice) = reader.facts().slice(crate::SESSION_FACTS).ok_or_else(|| "Art cannot be drawn: the recording holds no content facts".to_owned())?;
    if format != crate::SESSION_FACTS_FORMAT {
        return Err(format!("Art cannot be drawn: the recording's content facts are in format {format}, which this build does not read"));
    }
    open_pack(slice).map_err(|why| format!("Art cannot be drawn: {why}"))
}

fn dlc_label(layers: &[PackLayer], id: &str, hash: [u8; 32]) -> String {
    layers
        .iter()
        .find(|layer| layer.role == LayerRole::Dlc && layer.id == id && layer.hash == hash)
        .and_then(|layer| layer.dlc_name.clone())
        .unwrap_or_else(|| id.to_owned())
}

pub fn dlc_names(reader: &Reader, identity: &Identity) -> Vec<String> {
    let pack = session_pack(reader).ok();
    let layers = pack.as_deref().map_or(&[][..], |pack| pack.layers.as_slice());
    identity.dlc.iter().map(|dlc| dlc_label(layers, &dlc.id, dlc.hash)).collect()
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

#[derive(Default)]
struct Heavy {
    ideas: OnceLock<Result<Arc<IdeaCatalogue>, String>>,
    characters: OnceLock<Result<Arc<CharacterCatalogue>, String>>,
    static_ideas: OnceLock<Result<Arc<StaticIdeas>, String>>,
    static_characters: OnceLock<Result<Arc<StaticCharacters>, String>>,
    names: OnceLock<Result<Arc<NameLists>, String>>,
    stack: OnceLock<Result<Arc<crate::RecordedStack>, String>>,
    events: OnceLock<Arc<LazyEvents>>,
}

impl Heavy {
    fn any_loaded(&self) -> bool {
        self.ideas.get().is_some()
            || self.characters.get().is_some()
            || self.static_ideas.get().is_some()
            || self.static_characters.get().is_some()
            || self.names.get().is_some()
            || self.stack.get().is_some()
            || self.events.get().is_some()
    }

    fn any_sheddable(&self) -> bool {
        self.ideas.get().is_some()
            || self.characters.get().is_some()
            || self.stack.get().is_some()
    }
}

struct Mounted {
    dirs: (PathBuf, PathBuf),
    epoch: AtomicU64,
    install_backed: AtomicBool,
    opened: OnceLock<Result<Arc<Opened>, String>>,
    first_look: OnceLock<Option<(FoldersSeen, JoinHandle<()>)>>,
    localisation: OnceLock<Result<Arc<Localisation>, String>>,
    idea_tags: OnceLock<Result<Arc<IdeaTags>, String>>,
    heavy: RwLock<Arc<Heavy>>,
}

impl Mounted {
    fn new(dirs: (PathBuf, PathBuf), epoch: u64) -> Self {
        Self {
            dirs,
            epoch: AtomicU64::new(epoch),
            install_backed: AtomicBool::new(false),
            opened: OnceLock::new(),
            first_look: OnceLock::new(),
            localisation: OnceLock::new(),
            idea_tags: OnceLock::new(),
            heavy: RwLock::default(),
        }
    }

    fn heavy(&self) -> Arc<Heavy> {
        Arc::clone(&self.heavy.read().unwrap_or_else(PoisonError::into_inner))
    }
}

pub(crate) struct Content {
    pack: FactSlice,
    unread: Mutex<BTreeSet<String>>,
    identity: Identity,
    cache_hold: Mutex<CacheHold>,
    holding: AtomicBool,
    mounted: RwLock<Arc<Mounted>>,
}

impl Content {
    pub(crate) fn new(pack: FactSlice, identity: Identity) -> Self {
        Self {
            pack,
            unread: Mutex::default(),
            identity,
            cache_hold: Mutex::new(CacheHold { hold: false, initialized: false, loading: None }),
            holding: AtomicBool::new(false),
            mounted: RwLock::new(Arc::new(Mounted::new(
                content_reader_layers::install_dirs(),
                content_reader_layers::install_dirs_epoch(),
            ))),
        }
    }

    fn mounted(&self) -> Arc<Mounted> {
        let scoped = content_reader_layers::scoped_install_dirs();
        let epoch = content_reader_layers::install_dirs_epoch();
        let needs_rebind = |held: &Mounted| -> Option<(PathBuf, PathBuf)> {
            if !held.install_backed.load(Ordering::Acquire)
                && held.opened.get().is_some_and(Result::is_ok)
            {
                return None;
            }
            if scoped.is_some() {
                let effective = content_reader_layers::install_dirs();
                return (held.dirs != effective).then_some(effective);
            }
            if held.epoch.load(Ordering::Acquire) != epoch {
                let next = content_reader_layers::install_dirs();
                if held.dirs != next {
                    return Some(next);
                }
            }
            None
        };
        {
            let guard = self.mounted.read().unwrap_or_else(PoisonError::into_inner);
            if needs_rebind(&guard).is_none() {
                return Arc::clone(&guard);
            }
        }
        let fresh = {
            let mut guard = self.mounted.write().unwrap_or_else(PoisonError::into_inner);
            let Some(next_dirs) = needs_rebind(&guard) else {
                return Arc::clone(&guard);
            };
            let next = Arc::new(Mounted::new(next_dirs, epoch));
            *guard = Arc::clone(&next);
            next
        };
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
        fresh
    }

    fn current_mounted(&self) -> Arc<Mounted> {
        Arc::clone(&self.mounted.read().unwrap_or_else(PoisonError::into_inner))
    }

    fn heavy(&self) -> Arc<Heavy> {
        self.mounted().heavy()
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
        let mounted = self.current_mounted();
        {
            let mut heavy = mounted.heavy.write().unwrap_or_else(PoisonError::into_inner);
            *heavy = Arc::new(Heavy {
                static_ideas: heavy.static_ideas.clone(),
                static_characters: heavy.static_characters.clone(),
                names: heavy.names.clone(),
                events: heavy.events.clone(),
                ..Heavy::default()
            });
        }
        if let Some(Ok(opened)) = mounted.opened.get() {
            opened.content.layers.release_caches();
        }
        self.pack.release();
    }

    pub(crate) fn shed_heavy_caches(&self) {
        if let Some(Ok(opened)) = self.current_mounted().opened.get() {
            self.release_if_unheld(&opened.content.layers);
        }
        self.pack.release();
    }

    fn opened_in(&self, mounted: &Mounted) -> Result<Arc<Opened>, String> {
        let opened = mounted.opened.get_or_init(|| {
            let pack = open_pack(self.pack.clone())?;
            if pack.is_install_backed() {
                mounted.install_backed.store(true, Ordering::Release);
            }
            if let Some(why) = pack.binding_differs(&self.identity) {
                return Err(why);
            }
            let tables = pack.tables().ok();
            let (game_dir, user_dir) = mounted.dirs.clone();
            let options = ResolveOptions {
                game_dir,
                user_dir,
                cache_dir: cache_dir(),
            };
            let content = playback_shared(&self.identity, Ok(pack), &options).map_err(|error| format!("The recording's content stack is unreadable: {error}"))?;
            Ok(Arc::new(Opened { content, tables }))
        }).clone()?;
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

    fn opened(&self) -> Result<Arc<Opened>, String> {
        let mounted = self.mounted();
        self.opened_in(&mounted).inspect_err(|why| self.unread(why))
    }

    pub(crate) fn language(&self) -> &str {
        let language = &self.identity.language;
        language.strip_prefix("l_").unwrap_or(language)
    }

    pub(crate) fn lacking(&self) -> Option<[u8; 32]> {
        match self.opened() {
            Err(why) => Some(*blake3::hash(why.as_bytes()).as_bytes()),
            Ok(opened) => opened.content.as_recorded().err().map(|_| opened.content.layers.context_digest()),
        }
    }

    pub(crate) fn is_unsound(&self) -> bool {
        matches!(self.current_mounted().opened.get(), Some(Ok(opened)) if opened.content.layers.is_unsound())
    }

    pub(crate) fn hold(&self) {
        self.current_mounted().epoch.store(content_reader_layers::install_dirs_epoch(), Ordering::Release);
    }

    pub(crate) fn watch(&self) {
        let mounted = self.current_mounted();
        let Some(Ok(opened)) = mounted.opened.get() else { return };
        mounted.first_look.get_or_init(|| {
            let content = Arc::clone(&opened.content);
            let armed = content.layers.watch_folders();
            let look = move || drop(content.layers.admit_generation());
            Some((armed, std::thread::Builder::new().name("battleplan content look".into()).spawn(look).ok()?))
        });
    }

    pub(crate) fn is_as_read(&self) -> bool {
        let mounted = self.current_mounted();
        match mounted.opened.get() {
            None => true,
            Some(Err(_)) => false,
            Some(Ok(opened)) => {
                let layers = &opened.content.layers;
                let looking = mounted.first_look.get().and_then(Option::as_ref).is_some_and(|(armed, look)| !look.is_finished() && !layers.folders_may_have_changed_since(armed));
                !layers.is_unsound() && opened.content.as_recorded().is_ok() && (looking || layers.admit_generation().is_ok())
            }
        }
    }

    pub(crate) fn digest(&self, hash: &mut blake3::Hasher) {
        let mut field = |bytes: &[u8]| {
            hash.update(&(bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        };
        if let Some(lacking) = self.lacking() {
            field(&lacking);
        }
        for why in self.unread.lock().unwrap_or_else(PoisonError::into_inner).iter() {
            field(why.as_bytes());
        }
    }

    fn localised(&self) -> Result<Arc<Localisation>, String> {
        let mounted = self.mounted();
        mounted.localisation.get_or_init(|| {
            let opened = self.opened_in(&mounted)?;
            let dir = content_reader_layers::hash_cache_dir();
            let result = executable_tables::scope(opened.tables, || {
                localisation::read_shared(&opened.content.layers, self.language(), |layers, language| {
                    if dir.as_os_str().is_empty() {
                        localisation::read_packed(layers, language)
                    } else {
                        localisation::read_cached(layers, language, &dir).and_then(Localisation::packed)
                    }
                })
            })
            .map_err(|error| format!("The recording's localisation is unreadable: {error}"));
            self.release_if_unheld(&opened.content.layers);
            result
        }).clone().inspect_err(|why| self.unread(why))
    }

    pub(crate) fn scripting(&self) -> Result<Scripting, String> {
        let opened = self.opened()?;
        let localisation = self.localised()?;
        Ok(Scripting { content: Arc::clone(&opened.content), localisation, tables: opened.tables, language: self.language().to_owned() })
    }

    pub(crate) fn stack(&self) -> Result<Arc<crate::RecordedStack>, String> {
        self.heavy().stack.get_or_init(|| {
            let opened = self.opened()?;
            let localisation = self.localised()?;
            Ok(Arc::new(crate::RecordedStack::new(Arc::clone(&opened.content), localisation, self.language().to_owned(), opened.tables)))
        }).clone()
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
        if !layers.is_loading() && !self.cache_hold.lock().unwrap_or_else(PoisonError::into_inner).hold {
            layers.release_caches();
            self.pack.release();
        }
    }

    pub(crate) fn hold_caches(&self) {
        let mounted = self.current_mounted();
        let mut state = self.cache_hold.lock().unwrap_or_else(PoisonError::into_inner);
        state.hold = true;
        if state.loading.is_none()
            && let Some(Ok(opened)) = mounted.opened.get()
        {
            state.loading = Some(opened.content.layers.loading());
            self.holding.store(true, Ordering::Release);
        }
    }

    pub(crate) fn has_caches(&self) -> bool {
        self.holding.load(Ordering::Acquire) || self.current_mounted().heavy().any_loaded()
    }

    pub(crate) fn has_sheddable_caches(&self) -> bool {
        self.holding.load(Ordering::Acquire) || self.current_mounted().heavy().any_sheddable()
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
        let mounted = self.current_mounted();
        *mounted.heavy.write().unwrap_or_else(PoisonError::into_inner) = Arc::default();
        if let Some(Ok(opened)) = mounted.opened.get() {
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
        let mounted = self.mounted();
        let heavy = mounted.heavy();
        if let Some(Ok(ideas)) = heavy.static_ideas.get() {
            return Ok(HeldTags::FromStaticIdeas(Arc::clone(ideas)));
        }
        if let Some(Ok(ideas)) = heavy.ideas.get() {
            return Ok(HeldTags::FromIdeas(Arc::clone(&ideas.ideas)));
        }
        let tags = mounted.idea_tags.get_or_init(|| {
            let opened = self.opened_in(&mounted)?;
            let layers = &opened.content.layers;
            let result = executable_tables::scope(opened.tables, || {
                content_reader_script::registries().map_err(std::io::Error::other)?;
                content_reader_politics::ideas::read_tags(layers).map(Arc::new)
            })
            .map_err(|error| format!("The recording's politics content is unreadable: {error}"));
            self.release_if_unheld(layers);
            result
        }).clone().inspect_err(|why| self.unread(why))?;
        Ok(HeldTags::Direct(tags))
    }

    fn static_ideas(&self) -> Result<Arc<StaticIdeas>, String> {
        let heavy = self.heavy();
        if let Some(existing) = heavy.static_ideas.get() {
            return existing.clone();
        }
        heavy.static_ideas.get_or_init(|| {
            let opened = self.opened()?;
            let layers = &opened.content.layers;
            let _loading = layers.loading();
            let result = executable_tables::scope(opened.tables, || {
                content_reader_script::registries().map_err(std::io::Error::other)?;
                let defines = content_reader_defines::defines::for_layers(layers)?;
                let officers = crate::definitions::officers(&defines)?;
                let ideas = content_reader_politics::ideas::read_static(layers, &officers)?;
                Ok::<_, std::io::Error>(Arc::new(ideas))
            })
            .map_err(|error| format!("The recording's politics content is unreadable: {error}"));
            drop(_loading);
            self.release_if_unheld(layers);
            result
        }).clone().inspect_err(|why| self.unread(why))
    }

    fn static_characters(&self) -> Result<Arc<StaticCharacters>, String> {
        let heavy = self.heavy();
        heavy.static_characters.get_or_init(|| {
            let opened = self.opened()?;
            let layers = &opened.content.layers;
            let _loading = layers.loading();
            let result = executable_tables::scope(opened.tables, || {
                content_reader_script::registries().map_err(std::io::Error::other)?;
                let defines = content_reader_defines::defines::for_layers(layers)?;
                let officers = crate::definitions::officers(&defines)?;
                let (ideas, advisors, _) = content_reader_politics::ideas::read(layers, &officers)?;
                let _ = heavy.static_ideas.get_or_init(|| Ok(Arc::new(ideas.to_static_lookup())));
                drop(ideas);
                let per_file = characters::read_files(layers, content_reader_defines::defines::read)?;
                let (merged, _) = characters::merge_files(advisors, per_file);
                Ok::<_, std::io::Error>(Arc::new(merged.to_static_lookup()))
            })
            .map_err(|error| format!("The recording's politics content is unreadable: {error}"));
            drop(_loading);
            self.release_if_unheld(layers);
            result
        }).clone().inspect_err(|why| self.unread(why))
    }

    fn ideas(&self) -> Result<Arc<IdeaContent>, String> {
        let heavy = self.heavy();
        let ideas = heavy.ideas.get_or_init(|| {
            let opened = self.opened()?;
            let layers = &opened.content.layers;
            let result = executable_tables::scope(opened.tables, || {
                content_reader_script::registries().map_err(std::io::Error::other)?;
                let defines = content_reader_defines::defines::for_layers(layers)?;
                let officers = crate::definitions::officers(&defines)?;
                content_reader_politics::ideas::catalogue(layers, &officers)
            })
            .map_err(|error| format!("The recording's politics content is unreadable: {error}"));
            self.release_if_unheld(layers);
            result
        }).as_ref().map_err(Clone::clone).inspect_err(|why| self.unread(why))?;
        Ok(Arc::clone(&ideas.ideas))
    }

    fn characters(&self) -> Result<Arc<content_reader_key_names::characters::Characters>, String> {
        let heavy = self.heavy();
        let characters = heavy.characters.get_or_init(|| {
            let opened = self.opened()?;
            let layers = &opened.content.layers;
            let result = executable_tables::scope(opened.tables, || {
                content_reader_script::registries().map_err(std::io::Error::other)?;
                let defines = content_reader_defines::defines::for_layers(layers)?;
                let officers = crate::definitions::officers(&defines)?;
                content_reader_politics::ideas::characters(layers, &officers)
            })
            .map_err(|error| format!("The recording's politics content is unreadable: {error}"));
            self.release_if_unheld(layers);
            result
        }).as_ref().map_err(Clone::clone).inspect_err(|why| self.unread(why))?;
        Ok(Arc::clone(&characters.characters))
    }

    fn names(&self) -> Result<Arc<NameLists>, String> {
        self.heavy().names.get_or_init(|| {
            let opened = self.opened()?;
            let layers = &opened.content.layers;
            let result = executable_tables::scope(opened.tables, || {
                content_reader_script::registries().map_err(std::io::Error::other)?;
                content_reader_politics::names::read(layers).map(Arc::new)
            })
            .map_err(|error| format!("The recording's politics content is unreadable: {error}"));
            self.release_if_unheld(layers);
            result
        }).clone().inspect_err(|why| self.unread(why))
    }

    fn events(&self) -> Result<Arc<LazyEvents>, String> {
        let opened = self.opened()?;
        let heavy = self.heavy();
        Ok(Arc::clone(heavy.events.get_or_init(|| Arc::new(LazyEvents::from_content(Arc::clone(&opened.content), |layers| shared_key_names(layers, content_reader_defines::defines::read))))))
    }

    fn unread(&self, why: &str) {
        self.unread.lock().unwrap_or_else(PoisonError::into_inner).insert(why.to_owned());
    }

    fn release_if_unheld(&self) {
        if let Some(Ok(opened)) = self.current_mounted().opened.get() {
            Content::release_if_unheld(self, &opened.content.layers);
        }
    }

    fn loading_guard(&self) -> Option<Loading> {
        self.opened().ok().map(|opened| opened.content.layers.loading())
    }
}

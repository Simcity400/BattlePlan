use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use dashboard_base::flags::{Flags, Image, Unavailable};
use scene_marks::ArtId;
use widget_core::ArtAtlas;

pub const NO_GAME_FOLDER: &str = "Choose the game folder in Settings to draw flags; until then each flag is a named placeholder.";
pub const FLAG_EDGE: u32 = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Set {
    pub recording: PathBuf,
    pub game: Option<PathBuf>,
    pub user: Option<PathBuf>,
}

pub enum Done {
    Read { token: u64, result: Result<Arc<Flags>, String>, cpu_ns: u64 },
    Loaded { token: u64, handle: Arc<str>, result: Result<Image, Unavailable>, cpu_ns: u64 },
}

#[derive(Default)]
pub struct Art {
    token: u64,
    set: Option<Set>,
    flags: Option<Arc<Flags>>,
    reading: bool,
    sprites: HashMap<Arc<str>, (ArtId, bool)>,
    asked: Vec<Arc<str>>,
    next: u32,
    revision: u64,
    pub loaded: u64,
    pub placeholders: u64,
    pub cpu_ns: u64,
    pub reasons: BTreeMap<String, u64>,
    unregistered: Vec<(ArtId, String)>,
}

impl ArtAtlas for Art {
    fn sprite(&self, handle: &str) -> Option<ArtId> {
        self.sprites.get(handle).map(|(id, _)| *id)
    }

    fn revision(&self) -> u64 {
        self.revision
    }

    fn placeholder(&self, sprite: ArtId) -> bool {
        self.sprites.values().any(|(id, placeholder)| *id == sprite && *placeholder)
    }
}

pub fn read(path: &Path, choices: &BTreeMap<u64, u64>, game: &Path, user: &Path, cache: &Path) -> Result<Arc<Flags>, String> {
    let key = dashboard_base::SourceKey { source_id: "battleplan-flags".into(), revision: path.display().to_string() };
    let source = dashboard_base::Source::open_choosing(key, path.to_owned(), choices, &AtomicBool::new(false)).map_err(|error| format!("Couldn’t open the recording for its flags: {error}"))?;
    let options = content_reader_layers::ResolveOptions { game_dir: game.to_owned(), user_dir: user.to_owned(), cache_dir: cache.to_owned() };
    Flags::for_source(&source, &options).map(Arc::new).map_err(|error| format!("Couldn’t read the flags of the installation: {error}"))
}

impl Art {
    pub fn token(&self) -> u64 {
        self.token
    }

    pub fn flags(&self) -> Option<Arc<Flags>> {
        self.flags.clone()
    }

    pub fn show(&mut self, set: Option<Set>) -> Option<Set> {
        if self.set == set {
            return None;
        }
        self.token += 1;
        self.set = set.clone();
        self.flags = None;
        self.sprites.clear();
        self.asked.clear();
        self.revision += 1;
        self.reading = set.as_ref().is_some_and(|set| set.game.is_some() && set.user.is_some());
        set.filter(|_| self.reading)
    }

    pub fn wanted(&mut self, handles: Vec<Arc<str>>) -> Vec<Arc<str>> {
        let fresh: Vec<Arc<str>> = handles.into_iter().filter(|handle| !self.sprites.contains_key(handle) && !self.asked.contains(handle)).collect();
        if fresh.is_empty() {
            return fresh;
        }
        if self.set.as_ref().is_some_and(|set| set.game.is_none() || set.user.is_none()) {
            for handle in fresh {
                self.placeholder(handle, NO_GAME_FOLDER.to_owned());
            }
            return Vec::new();
        }
        if self.flags.is_none() {
            return Vec::new();
        }
        self.asked.extend(fresh.iter().cloned());
        fresh
    }

    fn id(&mut self) -> ArtId {
        let id = ArtId(self.next);
        self.next += 1;
        id
    }

    fn placeholder(&mut self, handle: Arc<str>, reason: String) {
        let id = self.id();
        self.sprites.insert(handle, (id, true));
        self.unregistered.push((id, reason.clone()));
        self.placeholders += 1;
        *self.reasons.entry(reason).or_default() += 1;
        self.revision += 1;
    }

    pub fn register(&mut self, renderer: &mut scene_render::Renderer, queue: &wgpu::Queue) {
        for (id, reason) in self.unregistered.drain(..) {
            let _ = renderer.set_art(queue, id, &reason, 0, 0, &[]);
        }
    }

    pub fn reply(&mut self, done: Done, renderer: &mut scene_render::Renderer, queue: &wgpu::Queue) -> Option<String> {
        let named = match done {
            Done::Read { token, result, cpu_ns } if token == self.token => {
                self.cpu_ns += cpu_ns;
                self.reading = false;
                match result {
                    Ok(flags) => {
                        self.flags = Some(flags);
                        self.revision += 1;
                        None
                    }
                    Err(why) => Some(why),
                }
            }
            Done::Loaded { token, handle, result, cpu_ns } if token == self.token => {
                self.cpu_ns += cpu_ns;
                self.asked.retain(|asked| *asked != handle);
                match result {
                    Ok(image) => {
                        let id = self.id();
                        match renderer.set_art(queue, id, &image.name, image.width, image.height, &image.rgba) {
                            Ok(()) => {
                                self.sprites.insert(handle, (id, false));
                                self.loaded += 1;
                                self.revision += 1;
                            }
                            Err(error) => self.placeholder(handle, error.to_string()),
                        }
                    }
                    Err(unavailable) => self.placeholder(handle, unavailable.reason),
                }
                None
            }
            Done::Read { .. } | Done::Loaded { .. } => None,
        };
        self.register(renderer, queue);
        named
    }
}

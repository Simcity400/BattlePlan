use super::{Composition, GameWindowError, GameWindowTooltip, RenderParams, Service, WindowCacheKey};
use content_reader_image::native::Decode;
use content_reader_layers::{
    ResolveOptions, ResolvedLayers,
    content::{
        ResolvedContent,
        visual::{Choice, RecordedMod},
    },
};
use std::{
    any::Any,
    collections::BTreeMap,
    hash::{Hash, Hasher},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Asked {
    pub kind: String,
    pub subject: String,
    pub source_id: String,
    pub revision: String,
    pub branch: u64,
    pub hour: i32,
}

#[derive(Clone)]
pub struct Facts {
    asked: Asked,
    read_hour: Option<i32>,
    notes: Vec<String>,
    value: Arc<dyn Any + Send + Sync>,
    fingerprint: [u8; 32],
}

struct Digest(sha2::Sha256);

impl Hasher for Digest {
    fn finish(&self) -> u64 {
        0
    }

    fn write(&mut self, bytes: &[u8]) {
        sha2::Digest::update(&mut self.0, bytes);
    }
}

fn digest(parts: impl FnOnce(&mut Digest)) -> [u8; 32] {
    let mut hasher = Digest(sha2::Digest::new());
    parts(&mut hasher);
    sha2::Digest::finalize(hasher.0).into()
}

impl Facts {
    pub fn new<T: Any + Send + Sync + Hash>(asked: Asked, read_hour: Option<i32>, value: T, notes: Vec<String>) -> Self {
        let fingerprint = digest(|hasher| {
            asked.hash(hasher);
            read_hour.hash(hasher);
            value.hash(hasher);
            notes.hash(hasher);
        });
        Self {
            asked,
            read_hour,
            notes,
            value: Arc::new(value),
            fingerprint,
        }
    }

    pub fn asked(&self) -> &Asked {
        &self.asked
    }

    pub fn read_hour(&self) -> Option<i32> {
        self.read_hour
    }

    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    pub fn fingerprint(&self) -> [u8; 32] {
        self.fingerprint
    }

    pub fn get<T: Any>(&self) -> Result<&T, GameWindowError> {
        self.value.downcast_ref::<T>().ok_or_else(|| {
            GameWindowError::failed(format!(
                "The facts read for the {} window are not the facts it draws.",
                self.asked.kind
            ))
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub scale: f32,
    pub sub_view: Option<String>,
    pub scroll: BTreeMap<String, f32>,
    pub unlocked_only: bool,
    pub draft: bool,
    pub design_name: Option<String>,
    pub name_caret: Option<usize>,
    pub saved_edit: Option<String>,
}

pub const DUPLICATE_DESIGN: &str = "designer:duplicate";
pub const RENAME_DESIGN: &str = "designer:rename";
pub const SAVE_DESIGN: &str = "designer:save";
pub const OPEN_TEMPLATE: &str = "designer:template:";
pub const OPEN_ORGANISATION: &str = "designer:organisation:";
pub const RESET_DESIGN: &str = "designer:reset";

pub struct Art {
    pub source_id: String,
    pub revision: String,
    pub content: Arc<ResolvedContent>,
    pub layers: ResolvedLayers,
    pub resolve: ResolveOptions,
    pub visual_revision: String,
    pub language: String,
    pub decode: Decode,
    pub warnings: Vec<String>,
}

pub struct Recorded<'a> {
    pub source_id: &'a str,
    pub revision: &'a str,
    pub content: Arc<ResolvedContent>,
    pub resolve: ResolveOptions,
    pub mods: &'a [RecordedMod],
    pub language: String,
}

impl Art {
    pub fn resolve(recorded: Recorded<'_>, visual_mods: &[Choice], cancel: &AtomicBool) -> Result<Self, GameWindowError> {
        let Recorded { source_id, revision, content, resolve, mods, language } = recorded;
        let mut layers = content.layers.with_own_store();
        let mut visual_revision = String::new();
        let mut warnings = Vec::new();
        let decode = match content_reader_settings::settings::read_keys(&resolve.user_dir) {
            Ok(keys) => keys.texture_decode(),
            Err(error) => {
                warnings.push(format!(
                    "settings.txt is unavailable ({error}); using default texture decode settings."
                ));
                Decode::default()
            }
        };
        if !visual_mods.is_empty() {
            let plan = content_reader_layers::content::visual::apply(&mut layers, &resolve, visual_mods, mods, cancel).map_err(|error| {
                if cancel.load(Ordering::SeqCst) {
                    GameWindowError::Cancelled
                } else {
                    GameWindowError::failed(format!("Could not apply visual mods: {error}"))
                }
            })?;
            visual_revision = plan.revision;
            warnings.extend(plan.warnings);
        }
        Ok(Self {
            source_id: source_id.to_owned(),
            revision: revision.to_owned(),
            content,
            layers,
            resolve,
            visual_revision,
            language,
            decode,
            warnings,
        })
    }

    pub fn is_current(&self) -> bool {
        let decode = content_reader_settings::settings::read_keys(&self.resolve.user_dir).map(|keys| keys.texture_decode()).unwrap_or_default();
        self.decode == decode && self.layers.admit_generation().is_ok()
    }

    pub fn is_whole(&self) -> bool {
        self.layers.layers.iter().all(|layer| layer.art_unmounted().is_none())
    }

    pub fn window_key(&self, window: &str) -> WindowCacheKey {
        WindowCacheKey {
            source_id: self.source_id.clone(),
            revision: self.revision.clone(),
            game_dir: self.resolve.game_dir.clone(),
            user_dir: self.resolve.user_dir.clone(),
            visual_revision: self.visual_revision.clone(),
            language: self.language.clone(),
            force_pow2_textures: self.decode.force_pow2_textures,
            art_stack: self.layers.art_stack_key(),
            window: window.to_owned(),
        }
    }

    pub fn params<'a>(
        &self,
        window_name: &'a str,
        facts: &Facts,
        view: &'a View,
        close_paths: &'a [&'a str],
        tooltips: &'a BTreeMap<String, GameWindowTooltip>,
    ) -> RenderParams<'a> {
        let mut extra_warnings = self.warnings.clone();
        extra_warnings.extend(facts.notes().iter().cloned());
        RenderParams {
            window_name,
            scale: view.scale,
            read_hour: facts.read_hour(),
            art_from_current_install: true,
            close_paths,
            tooltip_overrides: tooltips,
            extra_warnings,
            admitted_gen: None,
            scroll: &view.scroll,
        }
    }
}

pub struct Reads(pub Arc<playback_frames::Frames>);

impl Hash for Reads {
    fn hash<H: Hasher>(&self, _: &mut H) {}
}

pub fn request_of(facts: &Facts, view: &View, target: serde_json::Value) -> super::GameWindowRequest {
    let asked = facts.asked();
    super::GameWindowRequest {
        source_id: asked.source_id.clone(),
        revision: asked.revision.clone(),
        branch_id: asked.branch.to_string(),
        hour: asked.hour,
        kind: asked.kind.clone(),
        target,
        scale: view.scale,
        sub_view: view.sub_view.clone(),
        scroll: view.scroll.clone(),
    }
}

pub fn subject_of<'a>(facts: &'a Facts, prefix: &str, what: &str) -> Result<&'a str, GameWindowError> {
    facts.asked().subject.strip_prefix(prefix).filter(|id| !id.is_empty()).ok_or_else(|| GameWindowError::refused(format!("That row names no {what}.")))
}

#[derive(Clone, Copy)]
pub enum Subject<'a> {
    Equipment,
    Organisation,
    Event,
    Division,
    NavalBattle(&'a super::naval_battle::Shown),
    Refused { title: &'a str, why: &'a str },
}

pub struct Reading<'a> {
    pub asked: &'a Asked,
    pub frames: Option<&'a Arc<playback_frames::Frames>>,
    pub definitions: Option<&'a Arc<dataset::definitions::Definitions>>,
}

pub type Open = fn(Subject<'_>, &Reading<'_>) -> Result<(&'static dyn Window, Facts), GameWindowError>;

pub trait Window: Send + Sync {
    fn compose(
        &self,
        service: &Service,
        art: &Art,
        facts: &Facts,
        view: &View,
        cancel: &AtomicBool,
    ) -> Result<Composition, GameWindowError>;
}

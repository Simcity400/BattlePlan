use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::document::Document;
use crate::machine::{table, Event, Ignored, Kind, Machine, Outcome, Refusal, Token, Transition};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scheme {
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Motion {
    System,
    Full,
    Reduced,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChartMotion {
    Snappy,
    Smooth,
    Cinematic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrameRate {
    Thirty,
    Sixty,
    HundredTwenty,
    Uncapped,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackdropKind {
    Ambient,
    Solid,
    Image(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Backdrop {
    pub kind: BackdropKind,
    pub dim: u8,
    pub blur: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Appearance {
    pub scheme: Scheme,
    pub dark_theme: String,
    pub light_theme: String,
    pub contrast: f32,
    pub glass: f32,
    pub chrome_glass: f32,
    pub radius: f32,
    pub motion: Motion,
    pub chart_motion: ChartMotion,
    pub frame_rate: FrameRate,
    pub backdrop: Backdrop,
    pub workspace_backdrop: Option<Backdrop>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Theme {
    pub id: String,
    pub name: String,
    pub dark: BTreeMap<String, String>,
    pub light: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fonts {
    pub interface: String,
    pub display: String,
    pub tables: String,
    pub diagnostics: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Typography {
    pub advanced: bool,
    pub interface_size: u8,
    pub display_size: u8,
    pub diagnostics_size: u8,
    pub smoothing: bool,
    pub word_wrap: bool,
}

impl Default for Typography {
    fn default() -> Self {
        Typography { advanced: false, interface_size: 16, display_size: 14, diagnostics_size: 12, smoothing: true, word_wrap: true }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FontRole {
    Interface,
    Display,
    Tables,
    Diagnostics,
}

impl FontRole {
    pub const ALL: [FontRole; 4] = [FontRole::Interface, FontRole::Display, FontRole::Tables, FontRole::Diagnostics];

    pub fn sizes(self) -> Option<Range> {
        match self {
            FontRole::Interface => Some(INTERFACE_TEXT),
            FontRole::Display => Some(HEADING_TEXT),
            FontRole::Tables => None,
            FontRole::Diagnostics => Some(DIAGNOSTICS_TEXT),
        }
    }

    pub fn advanced(self) -> bool {
        matches!(self, FontRole::Display | FontRole::Diagnostics)
    }

    pub fn monospace(self) -> bool {
        self == FontRole::Diagnostics
    }
}

impl Fonts {
    pub fn get(&self, role: FontRole) -> &str {
        match role {
            FontRole::Interface => &self.interface,
            FontRole::Display => &self.display,
            FontRole::Tables => &self.tables,
            FontRole::Diagnostics => &self.diagnostics,
        }
    }

    fn slot(&mut self, role: FontRole) -> &mut String {
        match role {
            FontRole::Interface => &mut self.interface,
            FontRole::Display => &mut self.display,
            FontRole::Tables => &mut self.tables,
            FontRole::Diagnostics => &mut self.diagnostics,
        }
    }
}

impl Typography {
    pub fn size(&self, role: FontRole) -> Option<u8> {
        match role {
            FontRole::Interface => Some(self.interface_size),
            FontRole::Display => Some(self.display_size),
            FontRole::Tables => None,
            FontRole::Diagnostics => Some(self.diagnostics_size),
        }
    }

    fn size_slot(&mut self, role: FontRole) -> Option<&mut u8> {
        match role {
            FontRole::Interface => Some(&mut self.interface_size),
            FontRole::Display => Some(&mut self.display_size),
            FontRole::Tables => None,
            FontRole::Diagnostics => Some(&mut self.diagnostics_size),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Icon {
    Named(String),
    Image(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IconStyle {
    pub colour: Option<String>,
    pub icon: Option<Icon>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sidebar {
    pub shown: bool,
    pub width: u16,
    pub library_open: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folders {
    pub game: Option<PathBuf>,
    pub user: Option<PathBuf>,
    pub recordings: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PathSyntax {
    Windows,
    Unix,
}

impl PathSyntax {
    pub fn full(self, path: &Path) -> bool {
        let text = path.to_string_lossy();
        match self {
            PathSyntax::Unix => text.starts_with('/'),
            PathSyntax::Windows => {
                let bytes = text.as_bytes();
                let separator = |byte: u8| byte == b'\\' || byte == b'/';
                let drive = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && separator(bytes[2]);
                let shared = bytes.len() > 2 && separator(bytes[0]) && separator(bytes[1]) && text[2..].split(['\\', '/']).filter(|part| !part.is_empty()).count() >= 2;
                drive || shared
            }
        }
    }
}

pub fn not_full(what: &str, path: &Path) -> String {
    format!("The {what} must be a full path on this computer, and “{}” isn’t one. Choose the folder again.", path.display())
}

impl Folders {
    pub fn named(&self) -> [(&'static str, Option<&PathBuf>); 3] {
        [("game folder", self.game.as_ref()), ("user folder", self.user.as_ref()), ("recordings folder", self.recordings.as_ref())]
    }

    pub fn check(&self, syntax: PathSyntax) -> Result<(), Refusal> {
        match self.named().into_iter().find_map(|(what, path)| path.filter(|path| !syntax.full(path)).map(|path| (what, path))) {
            Some((what, path)) => Err(Refusal(not_full(what, path))),
            None => Ok(()),
        }
    }

    pub fn over(&self, saved: &Folders) -> Folders {
        let pick = |given: &Option<PathBuf>, saved: &Option<PathBuf>| given.clone().or_else(|| saved.clone());
        Folders { game: pick(&self.game, &saved.game), user: pick(&self.user, &saved.user), recordings: pick(&self.recordings, &saved.recordings) }
    }

    pub fn without(&self, aside: &Folders) -> Folders {
        let keep = |held: &Option<PathBuf>, aside: &Option<PathBuf>| held.clone().filter(|held| aside.as_ref() != Some(held));
        Folders { game: keep(&self.game, &aside.game), user: keep(&self.user, &aside.user), recordings: keep(&self.recordings, &aside.recordings) }
    }

    pub fn changed_from(&self, base: &Folders, onto: &Folders) -> Folders {
        let pick = |next: &Option<PathBuf>, base: &Option<PathBuf>, onto: &Option<PathBuf>| if next != base { next.clone() } else { onto.clone() };
        Folders { game: pick(&self.game, &base.game, &onto.game), user: pick(&self.user, &base.user, &onto.user), recordings: pick(&self.recordings, &base.recordings, &onto.recordings) }
    }

    pub fn kept(&self, syntax: PathSyntax) -> (Folders, Vec<String>) {
        let keep = |path: &Option<PathBuf>| path.clone().filter(|path| syntax.full(path));
        let dropped = self.named().into_iter().filter_map(|(what, path)| path.filter(|path| !syntax.full(path)).map(|path| not_full(what, path))).collect();
        (Folders { game: keep(&self.game), user: keep(&self.user), recordings: keep(&self.recordings) }, dropped)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapSettings {
    pub vsync: bool,
    pub interface_scale: u16,
    pub map_scale: Option<u16>,
    pub frame_limit: Option<u16>,
    pub fog: bool,
    pub diagnostics: bool,
    pub muted: bool,
    #[serde(default)]
    pub choices: crate::map_settings::MapChoices,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Channel {
    Stable,
    Nightly,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportBackend {
    Auto,
    MediaFoundation,
    Ffmpeg(Option<PathBuf>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub appearance: Appearance,
    pub fonts: Fonts,
    pub typography: Typography,
    pub sidebar_icons: BTreeMap<String, IconStyle>,
    pub widget_icons: BTreeMap<String, IconStyle>,
    pub themes: Vec<Theme>,
    pub sidebar: Sidebar,
    pub folders: Folders,
    pub map: MapSettings,
    pub channel: Channel,
    pub export_backend: ExportBackend,
    #[serde(default)]
    pub catalogue: CatalogueView,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CatalogueLook {
    #[default]
    List,
    Gallery,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GalleryColumns {
    #[default]
    Two,
    Three,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CatalogueView {
    pub look: CatalogueLook,
    pub columns: GalleryColumns,
}

pub const DEFAULT_THEME: &str = "battleplan";
pub const SIDEBAR_WIDTHS: std::ops::RangeInclusive<u16> = 200..=400;

impl Default for Settings {
    fn default() -> Self {
        let backdrop = Backdrop { kind: BackdropKind::Solid, dim: 55, blur: 0 };
        Settings {
            appearance: Appearance {
                scheme: Scheme::Dark,
                dark_theme: DEFAULT_THEME.into(),
                light_theme: DEFAULT_THEME.into(),
                contrast: 75.0,
                glass: 78.0,
                chrome_glass: 82.4,
                radius: 8.0,
                motion: Motion::System,
                chart_motion: ChartMotion::Smooth,
                frame_rate: FrameRate::Sixty,
                backdrop,
                workspace_backdrop: None,
            },
            fonts: Fonts::default(),
            typography: Typography::default(),
            sidebar_icons: BTreeMap::new(),
            widget_icons: BTreeMap::new(),
            themes: Vec::new(),
            sidebar: Sidebar { shown: true, width: 232, library_open: true },
            folders: Folders::default(),
            map: MapSettings { vsync: true, interface_scale: 100, map_scale: Some(100), frame_limit: None, fog: true, diagnostics: false, muted: false, choices: crate::map_settings::MapChoices::default() },
            channel: Channel::Stable,
            export_backend: ExportBackend::Auto,
            catalogue: CatalogueView::default(),
        }
    }
}

pub type Range = std::ops::RangeInclusive<f32>;
pub const CONTRAST: Range = 50.0..=100.0;
const CONTRAST_DEFAULT_BEFORE_VERSION_2: f32 = 100.0;
pub const GLASS: Range = 40.0..=100.0;
pub const CHROME_GLASS: Range = 40.0..=100.0;
pub const RADIUS: Range = 0.0..=18.0;
pub const BACKDROP_DIM: Range = 0.0..=90.0;
pub const BACKDROP_BLUR: Range = 0.0..=40.0;
pub const INTERFACE_TEXT: Range = 12.0..=20.0;
pub const HEADING_TEXT: Range = 12.0..=20.0;
pub const DIAGNOSTICS_TEXT: Range = 8.0..=20.0;
pub const INTERFACE_SCALE: Range = 50.0..=300.0;
pub const MAP_SCALE: Range = 50.0..=300.0;
pub const FRAME_LIMIT: Range = 1.0..=1000.0;

pub fn map_percent(scale: f32) -> u16 {
    (scale * 100.0).round().clamp(*MAP_SCALE.start(), *MAP_SCALE.end()) as u16
}

fn within(value: f32, range: Range, what: &str) -> Result<(), Refusal> {
    if value.is_finite() && range.contains(&value) { Ok(()) } else { Err(Refusal(format!("{what} runs from {} to {}.", range.start(), range.end()))) }
}

impl Document for Settings {
    const NAME: &'static str = "settings";
    const VERSION: u32 = 2;
    const OLDEST: u32 = 1;

    fn upgraded(mut self, from: u32) -> Self {
        if from < 2 && self.appearance.contrast == CONTRAST_DEFAULT_BEFORE_VERSION_2 {
            self.appearance.contrast = Settings::default().appearance.contrast;
        }
        self
    }

    fn check(&self) -> Result<(), Refusal> {
        let look = &self.appearance;
        within(look.contrast, CONTRAST, "Contrast")?;
        within(look.glass, GLASS, "Glass")?;
        within(look.chrome_glass, CHROME_GLASS, "Chrome glass")?;
        within(look.radius, RADIUS, "Corner radius")?;
        for backdrop in std::iter::once(&look.backdrop).chain(&look.workspace_backdrop) {
            within(f32::from(backdrop.dim), BACKDROP_DIM, "Backdrop dimming")?;
            within(f32::from(backdrop.blur), BACKDROP_BLUR, "Backdrop blur")?;
        }
        let sizes = &self.typography;
        within(f32::from(sizes.interface_size), INTERFACE_TEXT, "The interface text size")?;
        within(f32::from(sizes.display_size), HEADING_TEXT, "The heading text size")?;
        within(f32::from(sizes.diagnostics_size), DIAGNOSTICS_TEXT, "The diagnostics text size")?;
        if !SIDEBAR_WIDTHS.contains(&self.sidebar.width) {
            return Err(Refusal::new("The sidebar is between 200 and 400 pixels wide."));
        }
        within(f32::from(self.map.interface_scale), INTERFACE_SCALE, "Interface scale")?;
        if let Some(scale) = self.map.map_scale {
            within(f32::from(scale), MAP_SCALE, "Map interface scale")?;
        }
        if let Some(limit) = self.map.frame_limit {
            within(f32::from(limit), FRAME_LIMIT, "The map frame rate limit")?;
        }
        self.map.choices.check()?;
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for theme in &self.themes {
            if theme.name.trim().is_empty() {
                return Err(Refusal::new(NAME_A_THEME));
            }
            if !ids.insert(&theme.id) || !names.insert(theme.name.trim().to_lowercase()) {
                return Err(Refusal(theme_taken(&theme.name)));
            }
        }
        Ok(())
    }
}

pub const NAME_A_THEME: &str = "Enter a theme name.";

pub fn built_in(name: &str) -> String {
    format!("“{name}” is the name of a built-in theme. Choose another name.")
}

pub fn theme_taken(name: &str) -> String {
    format!("“{name}” is already a theme. Choose another name.")
}

impl Settings {
    pub fn choice(&self, use_for: &crate::files::ImageUse) -> Choice {
        use crate::files::ImageUse;
        let icon = |styles: &BTreeMap<String, IconStyle>, id: &String| Choice::Icon(styles.get(id).and_then(|style| style.icon.clone()));
        match use_for {
            ImageUse::Backdrop => Choice::Backdrop(self.appearance.backdrop.kind.clone()),
            ImageUse::WorkspaceBackdrop => Choice::Workspace(self.appearance.workspace_backdrop.as_ref().map(|backdrop| backdrop.kind.clone())),
            ImageUse::SidebarIcon(id) => icon(&self.sidebar_icons, id),
            ImageUse::WidgetIcon(kind) => icon(&self.widget_icons, kind),
        }
    }

    pub fn with_image(&self, image: String, use_for: &crate::files::ImageUse) -> Settings {
        use crate::files::ImageUse;
        let mut next = self.clone();
        let icon = |styles: &mut BTreeMap<String, IconStyle>, id: &String| styles.entry(id.clone()).or_default().icon = Some(Icon::Image(image.clone()));
        match use_for {
            ImageUse::Backdrop => next.appearance.backdrop.kind = BackdropKind::Image(image),
            ImageUse::WorkspaceBackdrop => {
                let base = next.appearance.workspace_backdrop.clone().unwrap_or_else(|| next.appearance.backdrop.clone());
                next.appearance.workspace_backdrop = Some(Backdrop { kind: BackdropKind::Image(image), ..base });
            }
            ImageUse::SidebarIcon(id) => icon(&mut next.sidebar_icons, id),
            ImageUse::WidgetIcon(kind) => icon(&mut next.widget_icons, kind),
        }
        next
    }

    pub fn with_font(&self, role: FontRole, family: &str) -> Settings {
        let mut next = self.clone();
        *next.fonts.slot(role) = family.trim().to_owned();
        next
    }

    pub fn with_size(&self, role: FontRole, size: u8) -> Settings {
        let mut next = self.clone();
        if let Some(slot) = next.typography.size_slot(role) {
            *slot = size;
        }
        next
    }

    pub fn role_changed(&self, role: FontRole) -> bool {
        !self.fonts.get(role).is_empty() || self.typography.size(role) != Typography::default().size(role)
    }

    pub fn with_role_reset(&self, role: FontRole) -> Settings {
        let mut next = self.with_font(role, "");
        if let (Some(slot), Some(size)) = (next.typography.size_slot(role), Typography::default().size(role)) {
            *slot = size;
        }
        next
    }

    pub fn typography_changed(&self) -> bool {
        self.fonts != Fonts::default() || Typography { advanced: false, ..self.typography } != Typography::default()
    }

    pub fn with_typography_reset(&self) -> Settings {
        let mut next = self.clone();
        next.fonts = Fonts::default();
        next.typography = Typography { advanced: self.typography.advanced, ..Typography::default() };
        next
    }

    pub fn drawn_families(&self) -> [Option<String>; 4] {
        let own = |family: &str| (!family.is_empty()).then(|| family.to_owned());
        let interface = own(&self.fonts.interface);
        let inherit = |family: &str| own(family).or_else(|| interface.clone());
        let diagnostics = if self.typography.advanced { own(&self.fonts.diagnostics) } else { None };
        [interface.clone(), inherit(&self.fonts.display), inherit(&self.fonts.tables), diagnostics]
    }

    pub fn drawn_diagnostics_size(&self) -> u8 {
        if self.typography.advanced { self.typography.diagnostics_size } else { Typography::default().diagnostics_size }
    }

    pub fn with_theme(&self, theme: Theme, replacing: Option<&str>) -> Settings {
        let mut next = self.clone();
        match replacing.and_then(|id| next.themes.iter_mut().find(|held| held.id == id)) {
            Some(held) => *held = theme,
            None => next.themes.push(theme),
        }
        next
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Backdrop(BackdropKind),
    Workspace(Option<BackdropKind>),
    Icon(Option<Icon>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeEditor {
    Closed,
    Editing { base: Option<Theme>, draft: Theme },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeEvent {
    Begin { base: Option<Theme>, draft: Theme },
    Edit(Theme),
    Save,
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeEffect {
    Save { theme: Theme, replacing: Option<String> },
}

impl Kind for ThemeEvent {
    fn kind(&self) -> &'static str {
        match self {
            ThemeEvent::Begin { .. } => "begin",
            ThemeEvent::Edit(_) => "edit",
            ThemeEvent::Save => "save",
            ThemeEvent::Cancel => "cancel",
        }
    }
}

impl Event for ThemeEvent {}

impl Kind for ThemeEffect {
    fn kind(&self) -> &'static str {
        "save"
    }
}

impl ThemeEditor {
    pub fn unsaved(&self) -> Option<&str> {
        match self {
            ThemeEditor::Editing { base, draft } if base.as_ref() != Some(draft) => Some(draft.name.trim()),
            _ => None,
        }
    }
}

impl Machine for ThemeEditor {
    type Event = ThemeEvent;
    type Effect = ThemeEffect;

    const TABLE: &'static [Transition] = table! {
        "closed", "begin" => "editing";
        "editing", "edit" => "editing";
        "editing", "save" => "closed" ["save"];
        "editing", "save" => "closed";
        "editing", "cancel" => "closed";
    };
    const RESTING: &'static [&'static str] = &["closed", "editing"];

    fn step(&mut self, event: ThemeEvent) -> Outcome<ThemeEffect> {
        match (&*self, event) {
            (ThemeEditor::Closed, ThemeEvent::Begin { base, draft }) => {
                *self = ThemeEditor::Editing { base, draft };
                Outcome::none()
            }
            (ThemeEditor::Editing { base, draft }, ThemeEvent::Edit(next)) => {
                if *draft == next {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                *self = ThemeEditor::Editing { base: base.clone(), draft: next };
                Outcome::none()
            }
            (ThemeEditor::Editing { draft, .. }, ThemeEvent::Save) if draft.name.trim().is_empty() => Outcome::refuse(NAME_A_THEME),
            (ThemeEditor::Editing { base, draft }, ThemeEvent::Save) => {
                let effect = (base.as_ref() != Some(draft)).then(|| ThemeEffect::Save { theme: draft.clone(), replacing: base.as_ref().map(|base| base.id.clone()) });
                *self = ThemeEditor::Closed;
                Outcome::Applied(effect.into_iter().collect())
            }
            (ThemeEditor::Editing { .. }, ThemeEvent::Cancel) => {
                *self = ThemeEditor::Closed;
                Outcome::none()
            }
            _ => Outcome::Ignored(Ignored::NotNow),
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            ThemeEditor::Closed => "closed",
            ThemeEditor::Editing { .. } => "editing",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        Vec::new()
    }
}

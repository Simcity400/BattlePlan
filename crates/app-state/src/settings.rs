use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use scene_style::FloatingSurface;
use serde::{Deserialize, Serialize};

use crate::document::{Document, Stored};
use crate::machine::{Event, Ignored, Machine, Outcome, Refusal, Token};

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Transparency {
    #[default]
    System,
    On,
    Off,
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CountryColours {
    #[default]
    #[serde(rename = "Fixed")]
    Adjusted,
    Raw,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExpandedAlign {
    #[default]
    TopCentre,
    TopLeft,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Appearance {
    pub scheme: Scheme,
    pub theme: String,
    pub motion: Motion,
    #[serde(default)]
    pub transparency: Transparency,
    pub chart_motion: ChartMotion,
    #[serde(default = "smooth_numbers")]
    pub smooth_numbers: bool,
    pub frame_rate: FrameRate,
    #[serde(default)]
    pub country_colours: CountryColours,
    #[serde(default)]
    pub expanded_align: ExpandedAlign,
    #[serde(default = "colour_saturation")]
    pub colour_saturation: u16,
}

fn colour_saturation() -> u16 {
    120
}

impl Appearance {
    pub fn saturation(&self) -> f32 {
        f32::from(self.colour_saturation) / 100.0
    }
}

fn smooth_numbers() -> bool {
    scene_style::Appearance::REFERENCE.smooth_numbers
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Backdrop {
    Ambient,
    Solid,
    Image(String),
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ImageLook {
    pub dim: u8,
    pub blur: u8,
}

impl Default for ImageLook {
    fn default() -> Self {
        Self { dim: crate::look::DIM_DEFAULT, blur: 0 }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ground {
    pub backdrop: Backdrop,
    #[serde(default)]
    pub image: ImageLook,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredImage {
    pub name: String,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pattern {
    None,
    Grid,
    Grain,
    Contours,
    Scanlines,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Panels {
    Glass,
    Flat,
    Outlined,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Corner {
    Points(u8),
    Round,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CornerRole {
    Panel,
    Overlay,
    Control,
    Chip,
    Mark,
    Round,
}

impl CornerRole {
    pub const ALL: [CornerRole; 6] = [CornerRole::Panel, CornerRole::Overlay, CornerRole::Control, CornerRole::Chip, CornerRole::Mark, CornerRole::Round];

    pub fn label(self) -> &'static str {
        match self {
            CornerRole::Panel => "Panels",
            CornerRole::Overlay => "Menus And Tips",
            CornerRole::Control => "Fields And Rows",
            CornerRole::Chip => "Chips And Buttons",
            CornerRole::Mark => "Bars",
            CornerRole::Round => "Play And Knobs",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Corners {
    pub scale: u16,
    pub panel: Corner,
    pub overlay: Corner,
    pub control: Corner,
    pub chip: Corner,
    pub mark: Corner,
    pub round: Corner,
}

impl Corners {
    pub fn get(&self, role: CornerRole) -> Corner {
        match role {
            CornerRole::Panel => self.panel,
            CornerRole::Overlay => self.overlay,
            CornerRole::Control => self.control,
            CornerRole::Chip => self.chip,
            CornerRole::Mark => self.mark,
            CornerRole::Round => self.round,
        }
    }

    pub fn with(mut self, role: CornerRole, corner: Corner) -> Self {
        *match role {
            CornerRole::Panel => &mut self.panel,
            CornerRole::Overlay => &mut self.overlay,
            CornerRole::Control => &mut self.control,
            CornerRole::Chip => &mut self.chip,
            CornerRole::Mark => &mut self.mark,
            CornerRole::Round => &mut self.round,
        } = corner;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeFonts {
    pub titles: String,
    pub text: String,
    pub figures: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FontRole {
    Titles,
    Text,
    Figures,
}

impl FontRole {
    pub const ALL: [FontRole; 3] = [FontRole::Titles, FontRole::Text, FontRole::Figures];

    pub fn label(self) -> &'static str {
        match self {
            FontRole::Titles => "Titles",
            FontRole::Text => "Text",
            FontRole::Figures => "Figures",
        }
    }
}

impl ThemeFonts {
    pub fn get(&self, role: FontRole) -> &str {
        match role {
            FontRole::Titles => &self.titles,
            FontRole::Text => &self.text,
            FontRole::Figures => &self.figures,
        }
    }

    pub fn with(&self, role: FontRole, family: &str) -> ThemeFonts {
        let mut next = self.clone();
        *match role {
            FontRole::Titles => &mut next.titles,
            FontRole::Text => &mut next.text,
            FontRole::Figures => &mut next.figures,
        } = family.trim().to_owned();
        next
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SurfaceOpacity {
    pub menus: u8,
    pub hovers: u8,
    pub popups: u8,
    pub dialogs: u8,
}

impl Default for SurfaceOpacity {
    fn default() -> Self {
        let [menus, hovers, popups, dialogs] = scene_style::FLOATING_OPACITY;
        Self { menus, hovers, popups, dialogs }
    }
}

impl SurfaceOpacity {
    pub fn get(self, kind: FloatingSurface) -> u8 {
        match kind {
            FloatingSurface::Menu => self.menus,
            FloatingSurface::Hover => self.hovers,
            FloatingSurface::Popup => self.popups,
            FloatingSurface::Dialog => self.dialogs,
        }
    }

    pub fn with(mut self, kind: FloatingSurface, value: u8) -> Self {
        *match kind {
            FloatingSurface::Menu => &mut self.menus,
            FloatingSurface::Hover => &mut self.hovers,
            FloatingSurface::Popup => &mut self.popups,
            FloatingSurface::Dialog => &mut self.dialogs,
        } = value;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeStyle {
    pub backdrop: Backdrop,
    pub image: ImageLook,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main: Option<Ground>,
    pub pattern: Pattern,
    pub panels: Panels,
    pub glass: u8,
    pub opacity: SurfaceOpacity,
    pub corners: Corners,
    pub fonts: ThemeFonts,
}

impl Default for ThemeStyle {
    fn default() -> Self {
        *crate::look::built_in_theme(crate::look::reference()).style
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeHalf {
    pub canvas: String,
    pub accent: String,
    pub glow: String,
    #[serde(default = "reference_contrast")]
    pub contrast: u8,
    #[serde(default)]
    pub colours: BTreeMap<String, String>,
    #[serde(default)]
    pub series: BTreeMap<usize, String>,
}

fn reference_contrast() -> u8 {
    crate::look::REFERENCE_CONTRAST
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Half {
    Dark,
    Light,
}

impl Half {
    pub const ALL: [Half; 2] = [Half::Dark, Half::Light];

    pub fn other(self) -> Half {
        match self {
            Half::Dark => Half::Light,
            Half::Light => Half::Dark,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Half::Dark => "dark",
            Half::Light => "light",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Theme {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark: Option<Box<ThemeHalf>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<Box<ThemeHalf>>,
    #[serde(default)]
    pub style: Box<ThemeStyle>,
}

impl Theme {
    pub fn half(&self, half: Half) -> Option<&ThemeHalf> {
        match half {
            Half::Dark => self.dark.as_deref(),
            Half::Light => self.light.as_deref(),
        }
    }

    pub fn half_mut(&mut self, half: Half) -> Option<&mut ThemeHalf> {
        match half {
            Half::Dark => self.dark.as_deref_mut(),
            Half::Light => self.light.as_deref_mut(),
        }
    }

    pub fn has(&self, half: Half) -> bool {
        self.half(half).is_some()
    }

    pub fn shown(&self, wanted: Half) -> Half {
        if self.has(wanted) { wanted } else { wanted.other() }
    }

    pub fn with_half(&self, half: Half, values: Option<ThemeHalf>) -> Theme {
        let mut next = self.clone();
        *match half {
            Half::Dark => &mut next.dark,
            Half::Light => &mut next.light,
        } = values.map(Box::new);
        next
    }

    pub fn images(&self) -> impl Iterator<Item = &str> {
        fn ground(backdrop: &Backdrop) -> Option<&str> {
            match backdrop {
                Backdrop::Image(name) => Some(name.as_str()),
                _ => None,
            }
        }
        ground(&self.style.backdrop).into_iter().chain(self.style.main.as_ref().and_then(|main| ground(&main.backdrop)))
    }
}

pub(crate) const NO_VARIANT: &str = "A theme needs a light or a dark variant.";

pub(crate) fn no_variant(half: Half) -> String {
    format!("This theme has no {} variant. Add one first.", half.word())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Typography {
    pub size: u8,
    pub word_wrap: bool,
}

impl Default for Typography {
    fn default() -> Self {
        Typography { size: 16, word_wrap: true }
    }
}

impl Typography {
    pub fn factor(&self) -> f32 {
        f32::from(self.size) / f32::from(Self::default().size)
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

pub const MAP_ICON: &str = "map";
pub const SIMULATOR_ICON: &str = "simulator";
pub const ANALYTICS_ICON: &str = "analytics";
pub const LIBRARY_ICON: &str = "library";

pub fn page_icon(id: &crate::layout::PageId) -> String {
    format!("page:{}", id.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sidebar {
    pub shown: bool,
    pub width: u16,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folders {
    pub game: Option<PathBuf>,
    #[serde(skip)]
    pub user: Option<PathBuf>,
    #[serde(skip)]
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
    #[serde(default = "map_muted")]
    pub muted: bool,
    #[serde(default)]
    pub choices: crate::map_settings::MapChoices,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlay: Option<OverlayPlace>,
}

fn map_muted() -> bool {
    true
}

pub const PLACE_WHOLE: u16 = 10_000;
pub(crate) const BAD_OVERLAY_PLACE: &str = "The full-screen controls are placed within the screen.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlayPlace {
    pub x: u16,
    pub y: u16,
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
    #[serde(default)]
    pub typography: Typography,
    pub sidebar_icons: BTreeMap<String, IconStyle>,
    pub widget_icons: BTreeMap<String, IconStyle>,
    pub themes: Vec<Theme>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub backdrops: Vec<StoredImage>,
    pub sidebar: Sidebar,
    pub folders: Folders,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub review_folders: bool,
    pub map: MapSettings,
    pub channel: Channel,
    pub export_backend: ExportBackend,
    #[serde(default)]
    pub catalogue: CatalogueView,
    #[serde(default)]
    pub show_hidden: bool,
    #[serde(default)]
    pub windows: WindowViews,
    #[serde(default, skip_serializing_if = "crate::widget_defaults::WidgetDefaults::is_empty")]
    pub widgets: crate::widget_defaults::WidgetDefaults,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub keys: crate::keys::Overrides,
    #[serde(default, deserialize_with = "crate::export::lenient", skip_serializing_if = "crate::export::Exports::is_empty")]
    pub exports: crate::export::Exports,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BattleSide {
    #[default]
    Details,
    Map,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DossierColumns {
    #[default]
    One,
    Two,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BattleView {
    pub land: BattleSide,
    pub naval: BattleSide,
    pub collapsed: bool,
    pub folds: BTreeMap<String, bool>,
    pub choices: BTreeMap<String, u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowViews {
    pub battle: BattleView,
    pub dossier_columns: DossierColumns,
    pub designers_unlocked_only: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub designs: Vec<CustomDesign>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomDesign {
    pub recording: String,
    pub branch: u64,
    pub source: String,
    pub hour: i32,
    pub edit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl Default for WindowViews {
    fn default() -> Self {
        Self { battle: BattleView::default(), dossier_columns: DossierColumns::default(), designers_unlocked_only: true, designs: Vec::new() }
    }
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

impl GalleryColumns {
    pub fn count(self) -> usize {
        match self {
            Self::Two => 2,
            Self::Three => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CatalogueView {
    pub look: CatalogueLook,
    pub columns: GalleryColumns,
}

pub(crate) const DEFAULT_THEME: &str = "battleplan";
pub const SIDEBAR_WIDTHS: std::ops::RangeInclusive<u16> = 200..=400;

impl Default for Settings {
    fn default() -> Self {
        Settings {
            appearance: Appearance {
                scheme: Scheme::Dark,
                theme: DEFAULT_THEME.into(),
                motion: Motion::System,
                transparency: Transparency::System,
                chart_motion: ChartMotion::Smooth,
                smooth_numbers: smooth_numbers(),
                frame_rate: FrameRate::Sixty,
                country_colours: CountryColours::default(),
                expanded_align: ExpandedAlign::default(),
                colour_saturation: colour_saturation(),
            },
            typography: Typography::default(),
            sidebar_icons: BTreeMap::new(),
            widget_icons: BTreeMap::new(),
            themes: Vec::new(),
            backdrops: Vec::new(),
            sidebar: Sidebar { shown: true, width: 232 },
            folders: Folders::default(),
            review_folders: false,
            map: MapSettings { vsync: true, interface_scale: DEFAULT_INTERFACE_SCALE, map_scale: Some(UNSCALED), frame_limit: None, fog: true, diagnostics: false, muted: map_muted(), choices: crate::map_settings::MapChoices::default(), overlay: None },
            channel: Channel::Stable,
            export_backend: ExportBackend::Auto,
            catalogue: CatalogueView::default(),
            show_hidden: false,
            windows: WindowViews::default(),
            widgets: crate::widget_defaults::WidgetDefaults::default(),
            keys: BTreeMap::new(),
            exports: crate::export::Exports::default(),
        }
    }
}

pub type Range = std::ops::RangeInclusive<f32>;
pub const TEXT_SIZE: Range = 12.0..=20.0;
pub const INTERFACE_SCALE: Range = 50.0..=300.0;
pub const UNSCALED: u16 = 100;
pub const DEFAULT_INTERFACE_SCALE: u16 = UNSCALED;
const INTERFACE_BASE_PERCENT: u16 = 90;
pub const INTERFACE_SCALES: [u16; 13] = [50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300];
pub type Room = [u32; 2];

pub(crate) const SMALLEST_LAYOUT: Room = [800, 600];

fn interface_basis_points(scale: u16) -> u32 {
    u32::from(scale) * u32::from(INTERFACE_BASE_PERCENT)
}

pub fn interface_zoom(scale: u16) -> f32 {
    interface_basis_points(scale) as f32 / 10_000.0
}

pub fn interface_fits(scale: u16, room: Room) -> bool {
    scale <= UNSCALED || room.into_iter().zip(interface_needs(scale)).all(|(have, need)| have >= need)
}

pub fn interface_needs(scale: u16) -> Room {
    SMALLEST_LAYOUT.map(|least| (least * interface_basis_points(scale)).div_ceil(10_000))
}

pub fn fitted_scale(chosen: u16, room: [u32; 2]) -> u16 {
    if interface_fits(chosen, room) {
        return chosen;
    }
    INTERFACE_SCALES.into_iter().filter(|step| *step < chosen && interface_fits(*step, room)).max().unwrap_or(DEFAULT_INTERFACE_SCALE)
}
pub const MAP_SCALE: Range = 50.0..=300.0;
pub const COLOUR_SATURATION: Range = 50.0..=200.0;
pub const FRAME_LIMIT: Range = 1.0..=1000.0;

pub fn map_percent(scale: f32) -> u16 {
    (scale * 100.0).round().clamp(*MAP_SCALE.start(), *MAP_SCALE.end()) as u16
}

pub(crate) fn within(value: f32, range: Range, what: &str) -> Result<(), Refusal> {
    if value.is_finite() && range.contains(&value) { Ok(()) } else { Err(Refusal(format!("{what} runs from {} to {}.", range.start(), range.end()))) }
}

impl Document for Settings {
    const NAME: &'static str = "settings";
    const VERSION: u32 = 2;
    const CONVERTS: &'static [u32] = &[1];

    fn converted(mut document: serde_json::Value, _from: u32) -> serde_json::Value {
        if document["map"]["interface_scale"] == 90 {
            document["map"]["interface_scale"] = UNSCALED.into();
        }
        document
    }

    fn read(bytes: &[u8]) -> serde_json::Result<Stored<Self>> {
        serde_json::from_slice(bytes)
    }

    fn write(stored: &Stored<Self>, out: &mut dyn std::io::Write) -> serde_json::Result<()> {
        serde_json::to_writer_pretty(out, stored)
    }

    fn json(&self) -> serde_json::Result<serde_json::Value> {
        serde_json::to_value(self)
    }

    fn check(&self) -> Result<(), Refusal> {
        within(f32::from(self.typography.size), TEXT_SIZE, "The text size")?;
        if !SIDEBAR_WIDTHS.contains(&self.sidebar.width) {
            return Err(Refusal::new("The sidebar is between 200 and 400 pixels wide."));
        }
        within(f32::from(self.map.interface_scale), INTERFACE_SCALE, "Interface scale")?;
        within(f32::from(self.appearance.colour_saturation), COLOUR_SATURATION, "Colour saturation")?;
        if let Some(scale) = self.map.map_scale {
            within(f32::from(scale), MAP_SCALE, "Map interface scale")?;
        }
        if let Some(limit) = self.map.frame_limit {
            within(f32::from(limit), FRAME_LIMIT, "The map frame rate limit")?;
        }
        self.map.choices.check()?;
        crate::keys::overrides_check(&self.keys)?;
        if self.map.overlay.is_some_and(|place| place.x > PLACE_WHOLE || place.y > PLACE_WHOLE) {
            return Err(Refusal::new(BAD_OVERLAY_PLACE));
        }
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for theme in &self.themes {
            if theme.name.trim().is_empty() {
                return Err(Refusal::new(NAME_A_THEME));
            }
            if !ids.insert(&theme.id) || !names.insert(theme.name.trim().to_lowercase()) {
                return Err(Refusal(theme_taken(&theme.name)));
            }
            if theme.dark.is_none() && theme.light.is_none() {
                return Err(Refusal(format!("The theme “{}”: {NO_VARIANT}", theme.name)));
            }
            crate::look::check_style(&theme.style).map_err(|why| Refusal(format!("The theme “{}”: {why}", theme.name)))?;
        }
        let mut stored = BTreeSet::new();
        for image in &self.backdrops {
            if !crate::look::stored_name(&image.name) || !stored.insert(&image.name) {
                return Err(Refusal(format!("The backdrop image “{}” isn’t one BattlePlan stored.", image.label)));
            }
        }
        for (what, styles) in [("sidebar", &self.sidebar_icons), ("widget", &self.widget_icons)] {
            for (id, style) in styles {
                if let Some(colour) = &style.colour {
                    crate::look::parse_colour(colour).map_err(|why| Refusal(format!("The {what} icon colour for “{id}”: {why}")))?;
                }
                if let Some(Icon::Image(name)) = &style.icon
                    && !crate::look::stored_name(name)
                {
                    return Err(Refusal(format!("The {what} icon image for “{id}” isn’t one BattlePlan stored.")));
                }
            }
        }
        Ok(())
    }
}

pub(crate) const NAME_A_THEME: &str = "Enter a theme name.";
pub const CLEAR_NOT_AVAILABLE: &str = "A clear backdrop isn’t available yet. Choose another backdrop to save this theme.";

pub fn built_in(name: &str) -> String {
    format!("“{name}” is the name of a built-in theme. Choose another name.")
}

pub(crate) fn theme_taken(name: &str) -> String {
    format!("“{name}” is already a theme. Choose another name.")
}

impl Settings {
    pub fn choice(&self, use_for: &crate::files::ImageUse, editing: Option<&Theme>) -> Choice {
        use crate::files::ImageUse;
        let icon = |styles: &BTreeMap<String, IconStyle>, id: &String| Choice::Icon(styles.get(id).and_then(|style| style.icon.clone()));
        match use_for {
            ImageUse::Backdrop | ImageUse::MainBackdrop => Choice::Backdrop(editing.map(|theme| (theme.style.backdrop.clone(), theme.style.main.clone()))),
            ImageUse::SidebarIcon(id) => icon(&self.sidebar_icons, id),
            ImageUse::WidgetIcon(kind) => icon(&self.widget_icons, kind),
        }
    }

    pub fn with_image(&self, image: String, label: &str, use_for: &crate::files::ImageUse) -> Settings {
        use crate::files::ImageUse;
        let mut next = self.clone();
        let icon = |styles: &mut BTreeMap<String, IconStyle>, id: &String| styles.entry(id.clone()).or_default().icon = Some(Icon::Image(image.clone()));
        match use_for {
            ImageUse::Backdrop | ImageUse::MainBackdrop => {
                if !next.backdrops.iter().any(|held| held.name == image) {
                    next.backdrops.push(StoredImage { name: image.clone(), label: label.to_owned() });
                }
            }
            ImageUse::SidebarIcon(id) => icon(&mut next.sidebar_icons, id),
            ImageUse::WidgetIcon(kind) => icon(&mut next.widget_icons, kind),
        }
        next
    }

    pub fn with_theme(&self, theme: Theme, replacing: Option<&str>) -> Settings {
        let mut next = self.clone();
        match replacing.and_then(|id| next.themes.iter_mut().find(|held| held.id == id)) {
            Some(held) => *held = theme,
            None => next.themes.push(theme),
        }
        next
    }

    pub fn without_backdrop(&self, name: &str) -> Settings {
        let mut next = self.clone();
        next.backdrops.retain(|held| held.name != name);
        next
    }

    pub fn uses_image(&self, name: &str) -> bool {
        let icon = |styles: &BTreeMap<String, IconStyle>| styles.values().any(|style| style.icon == Some(Icon::Image(name.to_owned())));
        self.backdrops.iter().any(|held| held.name == name) || self.themes.iter().any(|theme| theme.images().any(|held| held == name)) || icon(&self.sidebar_icons) || icon(&self.widget_icons)
    }

    pub fn without_theme(&self, id: &str) -> Settings {
        let mut next = self.clone();
        next.themes.retain(|theme| theme.id != id);
        if next.appearance.theme == id {
            next.appearance.theme = DEFAULT_THEME.into();
        }
        next
    }

    pub fn free_theme_id(&self) -> String {
        let taken = |id: &str| self.themes.iter().any(|theme| theme.id == id) || crate::look::built_in(id).is_some();
        (1..).map(|at: u32| format!("theme-{at}")).find(|id| !taken(id)).unwrap_or_default()
    }

    pub fn free_theme_name(&self, wanted: &str) -> String {
        let taken = |name: &str| {
            let name = name.trim().to_lowercase();
            self.themes.iter().any(|theme| theme.name.trim().to_lowercase() == name) || crate::look::built_ins().any(|theme| theme.name.to_lowercase() == name)
        };
        if !taken(wanted) {
            return wanted.to_owned();
        }
        (2..).map(|at: u32| format!("{wanted} {at}")).find(|name| !taken(name)).unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Backdrop(Option<(Backdrop, Option<Ground>)>),
    Icon(Option<Icon>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeEditor {
    Closed,
    Editing { base: Option<Theme>, draft: Theme, half: Half },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeEvent {
    Begin { base: Option<Theme>, draft: Theme, half: Half },
    Edit(Theme),
    Half(Half),
    Save,
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeEffect {
    Save { theme: Theme, replacing: Option<String> },
}

impl Event for ThemeEvent {}

impl ThemeEditor {
    pub fn unsaved(&self) -> Option<&str> {
        match self {
            ThemeEditor::Editing { base, draft, .. } if base.as_ref() != Some(draft) => Some(draft.name.trim()),
            _ => None,
        }
    }

    pub fn draft(&self) -> Option<&Theme> {
        match self {
            ThemeEditor::Editing { draft, .. } => Some(draft),
            ThemeEditor::Closed => None,
        }
    }

    pub fn half(&self) -> Option<Half> {
        match self {
            ThemeEditor::Editing { half, .. } => Some(*half),
            ThemeEditor::Closed => None,
        }
    }
}

impl Machine for ThemeEditor {
    type Event = ThemeEvent;
    type Effect = ThemeEffect;

    fn step(&mut self, event: ThemeEvent) -> Outcome<ThemeEffect> {
        match (&*self, event) {
            (ThemeEditor::Closed, ThemeEvent::Begin { draft, .. }) if draft.dark.is_none() && draft.light.is_none() => Outcome::refuse(NO_VARIANT),
            (ThemeEditor::Closed, ThemeEvent::Begin { base, draft, half }) => {
                let half = draft.shown(half);
                *self = ThemeEditor::Editing { base, draft, half };
                Outcome::none()
            }
            (ThemeEditor::Editing { .. }, ThemeEvent::Edit(next)) if next.dark.is_none() && next.light.is_none() => Outcome::refuse(NO_VARIANT),
            (ThemeEditor::Editing { base, draft, half }, ThemeEvent::Edit(next)) => {
                if *draft == next {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                let half = next.shown(*half);
                *self = ThemeEditor::Editing { base: base.clone(), draft: next, half };
                Outcome::none()
            }
            (ThemeEditor::Editing { half, .. }, ThemeEvent::Half(next)) if *half == next => Outcome::Ignored(Ignored::Unchanged),
            (ThemeEditor::Editing { draft, .. }, ThemeEvent::Half(next)) if !draft.has(next) => Outcome::refuse(no_variant(next)),
            (ThemeEditor::Editing { base, draft, .. }, ThemeEvent::Half(half)) => {
                *self = ThemeEditor::Editing { base: base.clone(), draft: draft.clone(), half };
                Outcome::none()
            }
            (ThemeEditor::Editing { draft, .. }, ThemeEvent::Save) if draft.name.trim().is_empty() => Outcome::refuse(NAME_A_THEME),
            (ThemeEditor::Editing { draft, .. }, ThemeEvent::Save) if draft.style.backdrop == Backdrop::Clear => Outcome::refuse(CLEAR_NOT_AVAILABLE),
            (ThemeEditor::Editing { base, draft, .. }, ThemeEvent::Save) => {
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

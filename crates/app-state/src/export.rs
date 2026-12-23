use std::path::{Path, PathBuf};
use std::sync::Arc;

use playback_clock::Extent;

use serde::{Deserialize, Serialize};
use widget_data::format::{grouped, percent_text};

use crate::layout::{Catalogue, PageId, Placement, PlacementId, Reads};
use crate::machine::{Event, Ignored, Machine, Mint, Outcome, Refusal, Token};
use crate::map::Place;
use crate::session::{Campaigns, Joins, Recording, RecordingId, Role};

mod board;
mod memory;

pub use board::{Arrange, Board, Edges, Laid, MAP_TILE, NO_PAGE, NO_PLACEMENT, Placed, STEP_SHARE, Sheet, Stage, Tile, reading};
pub use memory::{Exports, NAME_A_PRESET, Preset, lenient};

pub const BUSY: &str = "Another video export is already running. Wait for it to finish or cancel it first.";
pub const TOO_LARGE: &str = "Sizes go up to 2160p (3840 × 2160)";
pub const LONG_SIDE: u32 = 3840;
pub const SHORT_SIDE: u32 = 2160;
pub const DEFAULT_SIZE: [u32; 2] = [1920, 1080];
pub(crate) const DEFAULT_LENGTH: f64 = 60.0;
pub(crate) const MIN_DEFAULT_SPEED: f64 = 1.0;
pub const SIZE_LIMIT_INVALID: &str = "Choose a size above 0 MB.";
pub const MAP_INTERFACE_HELD: &str = "The game's map interface goes up to 300%";
pub(crate) const MAP_INTERFACE: std::ops::RangeInclusive<f32> = 0.5..=3.0;
pub const INTERFACE_STEPS: [u16; 4] = [75, 125, 150, 200];
pub const TALL_LAYOUT_WIDTH: f32 = 390.0;
pub const MIXED_CAMPAIGNS: &str = "An export can show one campaign at a time. Export the widgets separately or choose widgets from the same campaign.";
pub const SQUARE_LAYOUT_WIDTH: f32 = 540.0;
pub const READABLE: f32 = 1.0;
pub const STAMP_READING: f32 = 1.5;
pub const HOURS_A_DAY: f64 = 24.0;
const DAYS_A_YEAR: i64 = 365;
const DAYS_A_MONTH: i64 = 30;
pub const FRAMING_SLACK: f32 = 1e-3;
pub const CHOOSE_A_UNIT: &str = "Choose a unit to follow";
pub const CHOOSE_A_COUNTRY: &str = "Choose a country to follow";
pub const LOOP_FPS: [u32; 4] = [10, 15, 20, 25];
pub const SIZE_LIMITS: [f64; 2] = [20.0, 50.0];
pub const WHEEL_PIXELS_PER_LINE: f32 = 50.0;
pub type PixelSize = [u32; 2];
pub type FramePoint = [f32; 2];
pub(crate) const THUMB_SIZE: PixelSize = [120, 68];

impl Job {
    pub fn thumb(&self, framing: &KeyFraming) -> Job {
        let [width, height] = THUMB_SIZE;
        let config = ExportConfig { output: Output::Picture, at: f64::from(framing.hour), width, height, crop: Crop::FULL, date_stamp: false, size_limit: None, ..self.config };
        let camera = CameraSpec { mode: CameraMode::Fixed, ..(*self.framed.camera).clone() };
        let framed = Framed { place: Some(framing.place), camera: Box::new(camera), board: Box::new(Board { map: true, ..Board::default() }), preview: None, pending: None, ..self.framed.clone() };
        Job { config, framed, ..self.clone() }
    }
}
pub const LOOP_FPS_CHOICES: &str = "a loop frame rate of 10, 15, 20 or 25";
pub(crate) const DEFAULT_LOOP_SECONDS: f64 = 6.0;
pub const DEFAULT_LOOP_SIZE: [u32; 2] = [480, 480];
const LOOP_BOUND: [u32; 2] = [720, 720];
pub const CROP_MIN: f32 = 0.05;
pub const CUT_SECONDS: std::ops::RangeInclusive<f64> = 0.25..=5.0;
pub const BAD_CROP: &str = "The crop must lie inside the map's frame.";
pub(crate) const NO_VIEW_SIZE: &str = "The shown view has no size.";

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Crop {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Default for Crop {
    fn default() -> Self {
        Crop::FULL
    }
}

impl Crop {
    pub const FULL: Crop = Crop { x: 0.0, y: 0.0, width: 1.0, height: 1.0 };

    pub fn normalized(self) -> Self {
        let finite = |value: f32, otherwise: f32| if value.is_finite() { value } else { otherwise };
        let width = finite(self.width, 1.0).clamp(CROP_MIN, 1.0);
        let height = finite(self.height, 1.0).clamp(CROP_MIN, 1.0);
        Crop { x: finite(self.x, 0.0).clamp(0.0, 1.0 - width), y: finite(self.y, 0.0).clamp(0.0, 1.0 - height), width, height }
    }

    pub fn is_full(self) -> bool {
        self == Crop::FULL
    }

    pub fn fit(source: [u32; 2], output: [u32; 2]) -> Self {
        let aspect = |size: [u32; 2]| size[0].max(1) as f32 / size[1].max(1) as f32;
        let (source, output) = (aspect(source), aspect(output));
        let (width, height) = if output >= source { (1.0, source / output) } else { (output / source, 1.0) };
        Crop { x: (1.0 - width) / 2.0, y: (1.0 - height) / 2.0, width, height }.normalized()
    }
}

pub fn even(value: f64) -> u32 {
    let rounded = (value / 2.0).round() * 2.0;
    if rounded.is_finite() && rounded >= 2.0 { rounded.min(f64::from(u32::MAX - 1)) as u32 } else { 2 }
}

pub fn within(size: [u32; 2], bound: [u32; 2]) -> [u32; 2] {
    let factor = (f64::from(bound[0]) / f64::from(size[0].max(1))).min(f64::from(bound[1]) / f64::from(size[1].max(1))).min(1.0);
    [even(f64::from(size[0]) * factor), even(f64::from(size[1]) * factor)]
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Shape {
    View,
    #[default]
    Wide,
    Tall,
    Square,
}

impl Shape {
    pub const ALL: [Shape; 4] = [Shape::View, Shape::Wide, Shape::Tall, Shape::Square];

    pub fn label(self) -> &'static str {
        match self {
            Shape::View => "Custom",
            Shape::Wide => "16:9",
            Shape::Tall => "9:16",
            Shape::Square => "1:1",
        }
    }

    pub fn sizes(self) -> &'static [(&'static str, [u32; 2])] {
        match self {
            Shape::View => &[],
            Shape::Wide => &[("720p", [1280, 720]), ("1080p", [1920, 1080]), ("1440p", [2560, 1440]), ("2160p", [3840, 2160])],
            Shape::Tall => &[("1080 × 1920", [1080, 1920]), ("2160 × 3840", [2160, 3840])],
            Shape::Square => &[("1080 × 1080", [1080, 1080]), ("2160 × 2160", [2160, 2160])],
        }
    }

    pub fn loop_sizes(self) -> &'static [[u32; 2]] {
        match self {
            Shape::View => &[],
            Shape::Wide => &[[480, 270], [640, 360], [960, 540]],
            Shape::Tall => &[[270, 480], [360, 640], [540, 960]],
            Shape::Square => &[[480, 480], [720, 720], [1080, 1080]],
        }
    }

    pub fn usual_size(self, looped: bool, size: [u32; 2]) -> [u32; 2] {
        if looped {
            let sizes = self.loop_sizes();
            return sizes.get(sizes.len() / 2).copied().unwrap_or_else(|| within(size, LOOP_BOUND));
        }
        match self.sizes().iter().map(|(_, size)| *size).find(|size| size[0].min(size[1]) == DEFAULT_SIZE[1]) {
            Some(size) => size,
            None => {
                let grown = f64::from(DEFAULT_SIZE[1]) / f64::from(size[0].min(size[1]).max(1));
                within(size.map(|side| even(f64::from(side) * grown.max(1.0))), [LONG_SIDE, SHORT_SIDE])
            }
        }
    }

    pub fn aspect(self, viewport: Option<[u32; 2]>) -> Option<f32> {
        match self {
            Shape::View => viewport.filter(|view| !view.contains(&0)).map(|[width, height]| width as f32 / height as f32),
            Shape::Wide => Some(16.0 / 9.0),
            Shape::Tall => Some(9.0 / 16.0),
            Shape::Square => Some(1.0),
        }
    }

    pub(crate) fn reflow_base(self) -> f32 {
        match self {
            Shape::View | Shape::Wide => 1.0,
            Shape::Tall => 1080.0 / TALL_LAYOUT_WIDTH,
            Shape::Square => 1080.0 / SQUARE_LAYOUT_WIDTH,
        }
    }

}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum InterfaceScale {
    #[default]
    Auto,
    Percent(u16),
}

impl InterfaceScale {
    pub fn factor(self) -> f32 {
        match self {
            InterfaceScale::Auto => 1.0,
            InterfaceScale::Percent(percent) => f32::from(percent) / 100.0,
        }
    }

    pub fn label(self) -> String {
        match self {
            InterfaceScale::Auto => "Auto".to_owned(),
            InterfaceScale::Percent(percent) => percent_text(percent),
        }
    }
}

pub fn auto_scale(size: [u32; 2]) -> f32 {
    size[0].min(size[1]) as f32 / 1080.0
}

pub fn stamp_scale(size: [u32; 2], interface: InterfaceScale) -> f32 {
    auto_scale(size) * STAMP_READING * interface.factor()
}

pub fn map_interface_scale(size: [u32; 2], interface: InterfaceScale) -> f32 {
    (auto_scale(size) * interface.factor()).clamp(*MAP_INTERFACE.start(), *MAP_INTERFACE.end())
}

pub fn interface_held(size: [u32; 2], interface: InterfaceScale, map: bool) -> Option<&'static str> {
    (map && auto_scale(size) * interface.factor() > *MAP_INTERFACE.end() + 1e-4).then_some(MAP_INTERFACE_HELD)
}

pub fn parse_size_limit(text: &str) -> Result<f64, Refusal> {
    let text = text.trim();
    let digits = !text.is_empty() && text.chars().all(|ch| ch.is_ascii_digit() || ch == '.') && text.matches('.').count() <= 1;
    match text.parse::<f64>() {
        Ok(megabytes) if digits && megabytes.is_finite() && megabytes > 0.0 => Ok(megabytes),
        _ => Err(Refusal::new(SIZE_LIMIT_INVALID)),
    }
}

pub fn megabytes_label(megabytes: f64) -> String {
    let text = format!("{megabytes:.1}");
    format!("{} MB", text.strip_suffix(".0").unwrap_or(&text))
}

const SECONDS_A_MINUTE: f64 = 60.0;

pub fn megabytes_estimate(megabytes: f64) -> String {
    if megabytes >= 10.0 { format!("{} MB", grouped(megabytes.round() as u64)) } else { format!("{megabytes:.1} MB") }
}

pub fn span_text(hours: i64) -> String {
    let counted = |count: i64, one: &str| if count == 1 { format!("1 {one}") } else { format!("{} {one}s", grouped(count.unsigned_abs())) };
    let days = hours / HOURS_A_DAY as i64;
    let (years, months) = (days / DAYS_A_YEAR, (days % DAYS_A_YEAR) / DAYS_A_MONTH);
    match (years, months, days) {
        (0, 0, 0) => counted(hours, "hour"),
        (0, 0, days) => counted(days, "day"),
        (0, months, _) => counted(months, "month"),
        (years, 0, _) => counted(years, "year"),
        (years, months, _) => format!("{} {}", counted(years, "year"), counted(months, "month")),
    }
}

pub fn read_speed(text: &str, days: bool) -> Option<f64> {
    let text = text.trim().to_ascii_lowercase();
    let (number, hours) = match (text.strip_suffix('d'), text.strip_suffix('h')) {
        (Some(number), _) => (number, HOURS_A_DAY),
        (_, Some(number)) => (number, 1.0),
        _ => (text.as_str(), if days { HOURS_A_DAY } else { 1.0 }),
    };
    number.trim().parse::<f64>().ok().map(|speed| speed * hours).filter(|speed| speed.is_finite() && *speed > 0.0)
}

pub fn clock(seconds: f64) -> String {
    let whole = seconds.max(0.0).round() as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

pub fn read_clock(text: &str) -> Option<f64> {
    let text = text.trim();
    let seconds = match text.split_once(':') {
        Some((minutes, seconds)) => minutes.trim().parse::<f64>().ok()? * SECONDS_A_MINUTE + seconds.trim().parse::<f64>().ok()?,
        None => text.parse::<f64>().ok()?,
    };
    (seconds.is_finite() && seconds > 0.0).then_some(seconds)
}

pub fn time_left(seconds: f64) -> String {
    if seconds >= SECONDS_A_MINUTE { format!("about {} min left", (seconds / SECONDS_A_MINUTE).ceil()) } else { format!("about {} s left", seconds.ceil()) }
}

pub fn scale_percent(scale: f32) -> String {
    percent_text((scale * 100.0).round())
}

pub fn done_percent(done: u32, of: u32) -> f64 {
    (f64::from(done) * 100.0 / f64::from(of)).floor()
}

pub fn default_speed(from: i32, to: i32) -> f64 {
    (f64::from(to - from) / DEFAULT_LENGTH).ceil().max(MIN_DEFAULT_SPEED)
}

pub fn default_loop_speed(from: i32, to: i32) -> f64 {
    (f64::from(to - from) / DEFAULT_LOOP_SECONDS).max(MIN_DEFAULT_SPEED)
}

pub fn advanced_summary(config: &ExportConfig) -> Option<String> {
    let parts: Vec<String> = config.size_limit.map(megabytes_label).into_iter().chain((config.interface != InterfaceScale::Auto).then(|| config.interface.label())).collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CameraMode {
    #[default]
    Fixed,
    Scripted,
    Follow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FollowTarget {
    #[default]
    Front,
    Territory,
    Unit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitRef {
    Division(u64),
    Army(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyFraming {
    pub hour: i32,
    pub place: Place,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraSpec {
    pub mode: CameraMode,
    pub framings: Vec<KeyFraming>,
    pub follow: FollowTarget,
    pub country: Option<String>,
    pub country_slot: Option<u32>,
    pub unit: Option<UnitRef>,
    pub zoom: f32,
}

impl Default for CameraSpec {
    fn default() -> Self {
        CameraSpec { mode: CameraMode::Fixed, framings: Vec::new(), follow: FollowTarget::Front, country: None, country_slot: None, unit: None, zoom: 1.0 }
    }
}

impl CameraSpec {
    pub fn add_framing(&mut self, framing: KeyFraming) -> bool {
        if self.framings.iter().any(|held| held.hour == framing.hour) {
            return false;
        }
        let at = self.framings.partition_point(|held| held.hour < framing.hour);
        self.framings.insert(at, framing);
        true
    }

    pub(crate) fn reframe(&mut self, hour: i32, place: Place) -> bool {
        self.framings.iter_mut().find(|held| held.hour == hour).map(|held| held.place = place).is_some()
    }

    pub fn choose_country(&mut self, country: Option<String>, slot: Option<u32>) {
        if (self.country.as_ref(), self.country_slot) != (country.as_ref(), slot) {
            self.unit = None;
        }
        (self.country, self.country_slot) = (country, slot);
    }

    pub fn refusal(&self) -> Option<&'static str> {
        match self.mode {
            CameraMode::Follow if self.follow != FollowTarget::Unit && self.country.is_none() && self.country_slot.is_none() => Some(CHOOSE_A_COUNTRY),
            CameraMode::Follow if self.follow == FollowTarget::Unit && self.unit.is_none() => Some(CHOOSE_A_UNIT),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gesture {
    pub from: Place,
    pub drag: Option<([f32; 2], [f32; 2])>,
    pub notches: i32,
    pub at: [f32; 2],
    pub frame: [u32; 2],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReaderBinding {
    pub role: Role,
    pub revision: String,
    pub joins: Joins,
}

impl ReaderBinding {
    pub fn shown(campaigns: &Campaigns) -> Option<Arc<Self>> {
        Self::for_role(campaigns, campaigns.shown_role()?)
    }

    pub fn for_role(campaigns: &Campaigns, role: Role) -> Option<Arc<Self>> {
        let slot = campaigns.slot(role)?;
        let (recording, _) = slot.shown()?;
        Some(Arc::new(Self { role, revision: recording.revision.clone(), joins: slot.joins()?.clone() }))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Framed {
    #[serde(skip)]
    pub reader: Option<Arc<ReaderBinding>>,
    pub hour: i32,
    pub place: Option<Place>,
    #[serde(default)]
    pub projection_scale: Option<f32>,
    pub viewport: Option<[u32; 2]>,
    #[serde(default)]
    pub drill: Option<Drill>,
    #[serde(default)]
    pub map: Box<crate::map::ViewerOptions>,
    #[serde(skip)]
    pub span: Option<Extent>,
    #[serde(default)]
    pub camera: Box<CameraSpec>,
    #[serde(default)]
    pub board: Box<Board>,
    #[serde(skip)]
    pub preview: Option<i32>,
    #[serde(skip)]
    pub pending: Option<Place>,
    #[serde(skip)]
    pub opened: Option<Place>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drill {
    pub path: Vec<String>,
    pub title: String,
    #[serde(default)]
    pub drawn: Option<Placement>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Map,
    Widget(PageId, PlacementId),
    Page(PageId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fps {
    TwentyFour,
    Thirty,
    Sixty,
    OneTwenty,
}

pub const FPS_CHOICES: &str = "a frame rate of 24, 30, 60 or 120";

impl Fps {
    pub const ALL: [Fps; 4] = [Fps::TwentyFour, Fps::Thirty, Fps::Sixty, Fps::OneTwenty];

    pub fn per_second(self) -> u32 {
        match self {
            Fps::TwentyFour => 24,
            Fps::Thirty => 30,
            Fps::Sixty => 60,
            Fps::OneTwenty => 120,
        }
    }

    pub fn of(per_second: u32) -> Option<Fps> {
        Fps::ALL.into_iter().find(|fps| fps.per_second() == per_second)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quality {
    Standard,
    High,
    Max,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LoopFormat {
    #[default]
    Gif,
    Webp,
}

impl LoopFormat {
    pub fn label(self) -> &'static str {
        match self {
            LoopFormat::Gif => "GIF",
            LoopFormat::Webp => "WebP",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Seam {
    #[default]
    StartEqualsEnd,
    PingPong,
}

impl Seam {
    pub fn label(self) -> &'static str {
        match self {
            Seam::StartEqualsEnd => "Jump To Start",
            Seam::PingPong => "Back And Forth",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Output {
    Video,
    Loop(LoopFormat),
    Picture,
}

impl Output {
    pub fn extension(self) -> &'static str {
        match self {
            Output::Video => "mp4",
            Output::Loop(LoopFormat::Gif) => "gif",
            Output::Loop(LoopFormat::Webp) => "webp",
            Output::Picture => "png",
        }
    }

    pub fn moving(self) -> bool {
        !matches!(self, Output::Picture)
    }
}

pub fn size_refusal(width: u32, height: u32) -> Option<&'static str> {
    if width < 2 || height < 2 || width % 2 == 1 || height % 2 == 1 {
        return Some("Width and height must be even numbers of pixels.");
    }
    (width.max(height) > LONG_SIDE || width.min(height) > SHORT_SIDE).then_some(TOO_LARGE)
}

pub fn destination_for(path: &Path, output: Output) -> Result<PathBuf, Refusal> {
    let wanted = output.extension();
    match path.extension().and_then(|extension| extension.to_str()) {
        None => Ok(path.with_extension(wanted)),
        Some(extension) if extension.eq_ignore_ascii_case(wanted) => Ok(path.to_owned()),
        Some(_) => Err(Refusal(format!("The file name must end in .{wanted}."))),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExportConfig {
    pub from: i32,
    pub to: i32,
    pub hours_per_second: f64,
    pub skip_gaps: bool,
    pub cut_card_seconds: f64,
    pub width: u32,
    pub height: u32,
    pub fps: Fps,
    pub quality: Quality,
    pub date_stamp: bool,
    pub audio: bool,
    #[serde(default = "video")]
    pub output: Output,
    #[serde(default)]
    pub at: f64,
    #[serde(default)]
    pub crop: Crop,
    #[serde(default)]
    pub follow_pinned: bool,
    #[serde(default)]
    pub header: Header,
    #[serde(default)]
    pub shape: Shape,
    #[serde(default)]
    pub interface: InterfaceScale,
    #[serde(default)]
    pub size_limit: Option<f64>,
    #[serde(default)]
    pub auto_size: bool,
    #[serde(default)]
    pub auto_fps: bool,
    #[serde(default)]
    pub speed_kept: bool,
    #[serde(default)]
    pub seam: Seam,
    #[serde(default = "loop_fps")]
    pub loop_fps: u32,
}

fn loop_fps() -> u32 {
    15
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    pub title: bool,
    pub country: bool,
    pub path: bool,
    pub total: bool,
}

impl Default for Header {
    fn default() -> Self {
        Header { title: true, country: true, path: false, total: true }
    }
}

fn video() -> Output {
    Output::Video
}

impl ExportConfig {
    pub(crate) fn at_playhead(extent: Extent, playhead: i32) -> Self {
        ExportConfig { at: f64::from(playhead.clamp(extent.first, extent.last)), ..ExportConfig::new(extent) }
    }

    pub fn opening(extent: Extent, playhead: i32, span: Option<Extent>) -> Self {
        let clamped = span.map(|span| (span.first.clamp(extent.first, extent.last), span.last.clamp(extent.first, extent.last)));
        let (from, to) = clamped.filter(|(from, to)| from < to).unwrap_or((extent.first, extent.last));
        ExportConfig { from, to, hours_per_second: default_speed(from, to), ..ExportConfig::at_playhead(extent, playhead) }
    }

    pub fn new(extent: Extent) -> Self {
        ExportConfig {
            from: extent.first,
            to: extent.last,
            hours_per_second: default_speed(extent.first, extent.last),
            skip_gaps: true,
            cut_card_seconds: 1.0,
            width: 1920,
            height: 1080,
            fps: Fps::Sixty,
            quality: Quality::High,
            date_stamp: true,
            audio: false,
            output: Output::Video,
            at: f64::from(extent.first),
            crop: Crop::FULL,
            follow_pinned: false,
            header: Header::default(),
            shape: Shape::Wide,
            interface: InterfaceScale::Auto,
            size_limit: None,
            auto_size: false,
            auto_fps: false,
            speed_kept: false,
            seam: Seam::StartEqualsEnd,
            loop_fps: loop_fps(),
        }
    }

    pub fn seconds(&self) -> f64 {
        f64::from(self.to - self.from) / self.hours_per_second.max(f64::MIN_POSITIVE)
    }

    pub fn edited(self, mut next: ExportConfig) -> ExportConfig {
        let looped = matches!(next.output, Output::Loop(_));
        let loop_changed = looped != matches!(self.output, Output::Loop(_));
        if loop_changed {
            [next.width, next.height] = next.shape.usual_size(looped, [next.width, next.height]);
        }
        if looped && loop_changed {
            next.loop_fps = loop_fps();
            next.seam = Seam::StartEqualsEnd;
        }
        next.speed_kept |= self.speed_kept || next.hours_per_second != self.hours_per_second;
        let range_moved = (next.from, next.to) != (self.from, self.to);
        if (range_moved || loop_changed) && !next.speed_kept {
            next.hours_per_second = if looped { default_loop_speed(next.from, next.to) } else { default_speed(next.from, next.to) };
        }
        next
    }

    pub fn first_hour(&self) -> i32 {
        match self.output {
            Output::Picture => self.at.floor() as i32,
            Output::Video | Output::Loop(_) => self.from,
        }
    }

    pub fn check(&self, extent: Extent) -> Result<(), Refusal> {
        if self.output.moving() && (self.from >= self.to || self.from < extent.first || self.to > extent.last) {
            return Err(Refusal(format!("Choose a time range inside the recording, from hour {} to hour {}, that ends after it starts.", extent.first, extent.last)));
        }
        if !(self.hours_per_second.is_finite() && self.hours_per_second > 0.0) {
            return Err(Refusal::new("Choose a speed above zero hours a second."));
        }
        if !(self.cut_card_seconds.is_finite() && self.cut_card_seconds >= 0.0) {
            return Err(Refusal::new("Choose a cut card duration of zero seconds or more."));
        }
        if !(self.at.is_finite() && self.at >= f64::from(extent.first) && self.at <= f64::from(extent.last)) {
            return Err(Refusal(format!("Choose a picture hour inside the recording, from hour {} to hour {}.", extent.first, extent.last)));
        }
        if self.crop.normalized() != self.crop {
            return Err(Refusal::new(BAD_CROP));
        }
        if self.size_limit.is_some_and(|megabytes| !(megabytes.is_finite() && megabytes > 0.0)) {
            return Err(Refusal::new(SIZE_LIMIT_INVALID));
        }
        if matches!(self.output, Output::Loop(_)) && !LOOP_FPS.contains(&self.loop_fps) {
            return Err(Refusal(format!("Choose {LOOP_FPS_CHOICES}.")));
        }
        size_refusal(self.width, self.height).map_or(Ok(()), |why| Err(Refusal::new(why)))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub recording: RecordingId,
    pub branch: u64,
    pub extent: Extent,
    pub target: Target,
    pub config: ExportConfig,
    pub destination: Option<PathBuf>,
    pub framed: Framed,
}

impl Job {
    pub fn map(&self) -> bool {
        self.framed.board.map
    }

    pub fn size(&self) -> PixelSize {
        [self.config.width, self.config.height]
    }

    pub fn at(&self) -> (Shape, PixelSize, InterfaceScale) {
        (self.config.shape, self.size(), self.config.interface)
    }

    pub fn shows(&self, id: PlacementId) -> bool {
        (self.map() && id == MAP_TILE) || self.framed.board.shown(self.size()).contains(&id)
    }

    fn keep_preview_inside(&mut self) {
        let (from, to) = (self.config.from, self.config.to);
        self.framed.preview = self.framed.preview.map(|hour| hour.clamp(from, to));
    }

    pub fn placements(&self) -> Vec<Placement> {
        self.framed.board.placements(self.size())
    }

    pub fn source_role(&self, shown: Role) -> Result<Role, &'static str> {
        let read = self.placements().into_iter().map(|placement| match placement.reads {
            Reads::Shown => shown,
            Reads::Role(role) => role,
        });
        let mut roles = self.map().then_some(shown).into_iter().chain(read);
        let first = roles.next().unwrap_or(shown);
        roles.all(|other| other == first).then_some(first).ok_or(MIXED_CAMPAIGNS)
    }

    pub fn bound_recording<'a>(&self, campaigns: &'a Campaigns) -> Option<(Role, &'a Recording)> {
        let reader = self.framed.reader.as_ref()?;
        let slot = campaigns.slot(reader.role)?;
        let (recording, _) = slot.shown()?;
        let matches = recording.id == self.recording && recording.revision == reader.revision && slot.joins()? == &reader.joins;
        matches.then_some((reader.role, recording))
    }

    pub fn name(&self) -> String {
        let subject = match &self.target {
            Target::Map => "map".to_owned(),
            Target::Page(page) => page.0.clone(),
            Target::Widget(page, placement) => format!("{}-{}", page.0, placement.0),
        };
        format!("battleplan-{subject}.{}", self.config.output.extension())
    }

    pub fn source(&self) -> [u32; 2] {
        self.framed.viewport.unwrap_or([self.config.width, self.config.height])
    }

    pub fn preview_hour(&self) -> i32 {
        match self.config.output {
            Output::Picture => self.config.first_hour(),
            Output::Video | Output::Loop(_) => self.framed.preview.unwrap_or_else(|| self.config.first_hour()),
        }
    }

    pub fn fixed_framing(&self, crop: Crop, to: Place, fit_height: f32) -> ExportEvent {
        let inside = crop.x >= -FRAMING_SLACK && crop.y >= -FRAMING_SLACK && crop.x + crop.width <= 1.0 + FRAMING_SLACK && crop.y + crop.height <= 1.0 + FRAMING_SLACK;
        if inside {
            ExportEvent::Edit(ExportConfig { crop: crop.normalized(), ..self.config })
        } else {
            ExportEvent::Refix(Place { height: to.height / fit_height.max(f32::MIN_POSITIVE), ..to })
        }
    }

    pub fn default_crop(&self) -> Crop {
        Crop::fit(self.source(), [self.config.width, self.config.height])
    }

    pub fn framing_changed(&self) -> bool {
        match self.framed.camera.mode {
            CameraMode::Fixed => (self.config.crop.normalized() != self.default_crop() && !self.config.crop.is_full()) || self.framed.place != self.framed.opened.or(self.framed.place),
            CameraMode::Scripted => self.framed.pending.is_some() || self.framed.place.is_some_and(|opened| self.framed.camera.framings.iter().any(|framing| framing.hour == self.preview_hour() && framing.place != opened)),
            CameraMode::Follow => (self.framed.camera.zoom - 1.0).abs() > 1e-4,
        }
    }

}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Preview {
    Stale,
    Rendering(Token),
    Shown,
    Failed(String),
}

impl Preview {
    pub fn rendering(&self) -> Option<Token> {
        match self {
            Preview::Rendering(token) => Some(*token),
            Preview::Stale | Preview::Shown | Preview::Failed(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    #[default]
    Preparing,
    Rendering,
    Finalising,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub frame: u32,
    pub frames: u32,
    pub hour: i32,
    #[serde(default)]
    pub phase: Phase,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Exporting {
    Idle,
    Configuring { job: Job, preview: Preview, picking: Option<Token> },
    Running { job: Job, token: Token, progress: Progress },
    Done { job: Job, output: PathBuf, warnings: Vec<String>, bytes: Option<u64>, size: Option<[u32; 2]> },
    Failed { job: Job, why: String, partial: Option<i32>, token: Token },
    Saving { job: Job, token: Token },
    Cancelled { job: Job },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Export {
    state: Exporting,
    mint: Mint,
    behind: bool,
    selected: Option<PlacementId>,
    history: History,
    rendering_hour: Option<i32>,
}

#[derive(Clone, Debug, PartialEq)]
struct Draft {
    config: ExportConfig,
    board: Box<Board>,
    camera: Box<CameraSpec>,
    place: Option<Place>,
}

impl Draft {
    fn of(job: &Job) -> Self {
        Draft { config: job.config, board: job.framed.board.clone(), camera: job.framed.camera.clone(), place: job.framed.place }
    }

    fn onto(self, job: &mut Job) {
        (job.config, job.framed.board, job.framed.camera, job.framed.place) = (self.config, self.board, self.camera, self.place);
        job.framed.pending = None;
        job.keep_preview_inside();
    }
}

const FRAMING_BURST: &str = "framing";

#[derive(Clone, Debug, Default, PartialEq)]
struct History {
    undo: Vec<Draft>,
    redo: Vec<Draft>,
    burst: Option<String>,
}

impl History {
    fn note(&mut self, before: Draft, burst: Option<String>) {
        if burst.is_none() || self.burst != burst {
            self.undo.push(before);
        }
        self.redo.clear();
        self.burst = burst;
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ExportEvent {
    #[serde(skip)]
    Configure { recording: RecordingId, branch: u64, extent: Extent, target: Target, framed: Framed },
    #[serde(skip)]
    Moved { recording: RecordingId, branch: u64, extent: Extent, hour: i32, span: Option<Extent>, reader: Option<Arc<ReaderBinding>>, map: Box<crate::map::ViewerOptions> },
    Edit(ExportConfig),
    Drilled(Option<Drill>),
    Camera(CameraSpec),
    Board(Box<Board>),
    Select(Option<PlacementId>),
    Undo,
    Redo,
    Placed(Place),
    Seek(i32),
    Frame(Place),
    Refix(Place),
    ResetFraming,
    Reframe(Gesture),
    Destination(PathBuf),
    Viewport([u32; 2]),
    Preview,
    PreviewShown { token: Token },
    PreviewFailed { token: Token, why: String },
    Start,
    Picked { token: Token, path: Option<PathBuf> },
    Progress { token: Token, progress: Progress },
    Finished { token: Token, output: PathBuf, warnings: Vec<String>, bytes: Option<u64>, size: Option<[u32; 2]> },
    NotFinished { token: Token, why: String, partial: Option<i32> },
    Cancel,
    Retry,
    SavePartial,
    Reveal,
    OpenFile,
    CopyFile,
    Another,
    Dismiss,
    Hide,
    Show,
    #[serde(skip)]
    Closed(RecordingId),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExportEffect {
    RenderPreview { token: Token, job: Box<Job> },
    Pick { token: Token, name: String, output: Output },
    Start { token: Token, job: Box<Job> },
    Cancel { token: Token },
    SavePartial { token: Token, job: Box<Job> },
    Forget { token: Token },
    Reveal { path: PathBuf },
    Open { path: PathBuf },
    Copy { path: PathBuf },
    Reframe { gesture: Box<Gesture>, job: Box<Job> },
}

impl Event for ExportEvent {
    fn reply(&self) -> Option<Token> {
        match self {
            ExportEvent::PreviewShown { token }
            | ExportEvent::PreviewFailed { token, .. }
            | ExportEvent::Picked { token, .. }
            | ExportEvent::Progress { token, .. }
            | ExportEvent::Finished { token, .. }
            | ExportEvent::NotFinished { token, .. } => Some(*token),
            _ => None,
        }
    }
}

impl Default for Export {
    fn default() -> Self {
        Export { state: Exporting::Idle, mint: Mint::default(), behind: false, selected: None, history: History::default(), rendering_hour: None }
    }
}

impl Export {
    pub fn state(&self) -> &Exporting {
        &self.state
    }

    pub fn running(&self) -> bool {
        matches!(self.state, Exporting::Running { .. } | Exporting::Saving { .. })
    }

    pub fn behind(&self) -> bool {
        self.behind
    }

    pub fn selected(&self) -> Option<PlacementId> {
        self.selected
    }

    pub fn can_undo(&self) -> bool {
        !self.history.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.history.redo.is_empty()
    }

    pub(crate) fn wear(&mut self, dress: impl FnOnce(&Job) -> Option<Job>, undoable: bool) -> Outcome<ExportEffect> {
        let Exporting::Configuring { job, preview, .. } = &mut self.state else { return Outcome::Ignored(Ignored::NotNow) };
        let Some(next) = dress(job).filter(|next| next != job) else { return Outcome::Ignored(Ignored::Unchanged) };
        let before = Draft::of(job);
        *job = next;
        job.keep_preview_inside();
        *preview = Preview::Stale;
        self.rendering_hour = None;
        self.selected = self.selected.filter(|id| job.shows(*id));
        if undoable {
            self.history.note(before, None);
        }
        Outcome::none()
    }

    pub(crate) fn change(&mut self, catalogue: &Catalogue, id: PlacementId, change: crate::layout::Change) -> Outcome<ExportEffect> {
        let Exporting::Configuring { job, .. } = &self.state else { return Outcome::Ignored(Ignored::NotNow) };
        let Some(tile) = job.framed.board.tile(id) else { return Outcome::refuse(crate::pages::NO_WIDGET) };
        let burst = match &change {
            crate::layout::Change::Zoom(_) => Some(format!("zoom {}", id.0)),
            crate::layout::Change::Option(name, crate::layout::OptionValue::Count(_)) => Some(format!("{name} {}", id.0)),
            _ => None,
        };
        match catalogue.changed(&tile.placement, change) {
            Ok(placement) => {
                let board = job.framed.board.changed(id, placement);
                self.edit(ExportEvent::Board(Box::new(board)), burst)
            }
            Err(refusal) => Outcome::Refused(refusal),
        }
    }

    pub(crate) fn saved(&mut self, id: PlacementId, placement: Option<Placement>) {
        if let Exporting::Configuring { job, .. } = &mut self.state
            && let (Some(placement), Some(tile)) = (placement, job.framed.board.tiles.iter_mut().find(|tile| tile.id() == id))
        {
            tile.opened = Placement { id, cell: tile.opened.cell, ..placement };
        }
    }

    fn edit(&mut self, event: ExportEvent, burst: Option<String>) -> Outcome<ExportEffect> {
        let before = match &self.state {
            Exporting::Configuring { job, .. } => Some(Draft::of(job)),
            _ => None,
        };
        let outcome = self.act(event);
        if let (Some(before), Exporting::Configuring { job, .. }) = (before, &self.state)
            && outcome.applied()
            && before != Draft::of(job)
        {
            self.history.note(before, burst);
        }
        outcome
    }

    fn turned_back(&mut self, redo: bool) -> Outcome<ExportEffect> {
        let Exporting::Configuring { job, preview, .. } = &mut self.state else { return Outcome::Ignored(Ignored::NotNow) };
        let (from, to) = if redo { (&mut self.history.redo, &mut self.history.undo) } else { (&mut self.history.undo, &mut self.history.redo) };
        let Some(draft) = from.pop() else { return Outcome::Ignored(Ignored::Unchanged) };
        to.push(Draft::of(job));
        draft.onto(job);
        self.history.burst = None;
        self.selected = self.selected.filter(|id| job.shows(*id));
        self.rendering_hour = None;
        *preview = Preview::Stale;
        Outcome::none()
    }

    fn start(&mut self, job: Job) -> Outcome<ExportEffect> {
        let token = self.mint.next();
        self.rendering_hour = None;
        self.state = Exporting::Running { job: job.clone(), token, progress: Progress { hour: job.config.first_hour(), ..Progress::default() } };
        let job = Job { framed: Framed { preview: None, pending: None, ..job.framed }, ..job };
        Outcome::one(ExportEffect::Start { token, job: Box::new(job) })
    }

    fn set_behind(&mut self, behind: bool) -> Outcome<ExportEffect> {
        if self.behind == behind {
            return Outcome::Ignored(Ignored::Unchanged);
        }
        self.behind = behind;
        Outcome::none()
    }

    fn leave_failed(&mut self, next: Exporting) -> Outcome<ExportEffect> {
        let held = match &self.state {
            Exporting::Failed { token, partial: Some(_), .. } => Some(*token),
            _ => None,
        };
        self.rendering_hour = None;
        self.state = next;
        held.map_or_else(Outcome::none, |token| Outcome::one(ExportEffect::Forget { token }))
    }
}

impl Machine for Export {
    type Event = ExportEvent;
    type Effect = ExportEffect;

    fn step(&mut self, event: ExportEvent) -> Outcome<ExportEffect> {
        if let Some(token) = event.reply() {
            if !self.awaiting().contains(&token) {
                return Outcome::Ignored(Ignored::Stale);
            }
        }
        match event {
            ExportEvent::Undo => self.turned_back(false),
            ExportEvent::Redo => self.turned_back(true),
            ExportEvent::Edit(_) | ExportEvent::Camera(_) | ExportEvent::Board(_) | ExportEvent::ResetFraming => {
                let zoomed = match (&self.state, &event) {
                    (Exporting::Configuring { job, .. }, ExportEvent::Edit(next)) => ExportConfig { crop: next.crop, ..job.config } == *next,
                    (Exporting::Configuring { job, .. }, ExportEvent::Camera(next)) => CameraSpec { zoom: next.zoom, ..(*job.framed.camera).clone() } == *next,
                    _ => false,
                };
                self.edit(event, zoomed.then(|| FRAMING_BURST.to_owned()))
            }
            ExportEvent::Frame(_) | ExportEvent::Refix(_) => self.edit(event, Some(FRAMING_BURST.to_owned())),
            event => self.act(event),
        }
    }

    fn kind(&self) -> &'static str {
        match self.state {
            Exporting::Idle => "idle",
            Exporting::Configuring { .. } => "configuring",
            Exporting::Running { .. } => "running",
            Exporting::Done { .. } => "done",
            Exporting::Failed { .. } => "failed",
            Exporting::Saving { .. } => "saving",
            Exporting::Cancelled { .. } => "cancelled",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        match &self.state {
            Exporting::Configuring { preview: Preview::Rendering(token), picking, .. } => std::iter::once(*token).chain(*picking).collect(),
            Exporting::Configuring { picking: Some(token), .. } | Exporting::Running { token, .. } | Exporting::Saving { token, .. } => vec![*token],
            _ => Vec::new(),
        }
    }
}

impl Export {
    fn act(&mut self, event: ExportEvent) -> Outcome<ExportEffect> {
        match (&mut self.state, event) {
            (Exporting::Running { .. } | Exporting::Saving { .. }, ExportEvent::Configure { .. }) => Outcome::refuse(BUSY),
            (_, ExportEvent::Configure { recording, branch, extent, target, framed }) => {
                self.behind = false;
                let framed = Framed { opened: framed.opened.or(framed.place), ..framed };
                (self.selected, self.history) = (None, History::default());
                let config = ExportConfig::opening(extent, framed.hour, framed.span);
                let framed = Framed { preview: Some(framed.hour.clamp(config.from, config.to)), ..framed };
                let job = Job { recording, branch, extent, target, config, destination: None, framed };
                self.leave_failed(Exporting::Configuring { job, preview: Preview::Stale, picking: None })
            }
            (Exporting::Configuring { job, preview, picking }, ExportEvent::Moved { recording, branch, extent, hour, span, reader, map }) => {
                let same_source = job.recording == recording && job.branch == branch && job.extent == extent && job.framed.reader == reader;
                if same_source && job.framed.map == map {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                if !same_source {
                    let defaults = ExportConfig::opening(extent, hour, span);
                    job.framed.span = span;
                    job.config = job.config.edited(ExportConfig { from: defaults.from, to: defaults.to, at: defaults.at, ..job.config });
                    job.recording = recording;
                    job.branch = branch;
                    job.extent = extent;
                    job.framed.reader = reader;
                    job.framed.hour = hour.clamp(extent.first, extent.last);
                    job.framed.preview = Some(job.framed.hour.clamp(job.config.from, job.config.to));
                    job.framed.pending = None;
                    job.framed.camera.choose_country(map.country.clone(), map.country_slot);
                    job.framed.camera.unit = None;
                    self.history = History::default();
                }
                job.framed.map = map;
                self.rendering_hour = None;
                *preview = Preview::Stale;
                *picking = None;
                Outcome::none()
            }
            (Exporting::Configuring { job, preview, .. }, ExportEvent::Edit(config)) => {
                let mut config = job.config.edited(config);
                if config.output == Output::Picture && job.config.output.moving() {
                    config.at = f64::from(job.preview_hour().clamp(job.extent.first, job.extent.last));
                }
                if config == job.config {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                if let Err(refusal) = config.check(job.extent) {
                    return Outcome::Refused(refusal);
                }
                if config.output != job.config.output {
                    job.destination = None;
                }
                if config.output != job.config.output || (config.output == Output::Picture && config.at != job.config.at) {
                    job.framed.preview = Some((config.at.floor() as i32).clamp(config.from, config.to)).filter(|_| job.config.output == Output::Picture).or(job.framed.preview);
                    job.framed.pending = None;
                } else if config.output.moving() && (config.from, config.to) != (job.config.from, job.config.to) {
                    job.framed.preview = job.framed.preview.map(|hour| hour.clamp(config.from, config.to));
                    job.framed.pending = None;
                }
                job.config = config;
                self.selected = self.selected.filter(|id| job.shows(*id));
                self.rendering_hour = None;
                *preview = Preview::Stale;
                Outcome::none()
            }
            (Exporting::Configuring { job, .. }, ExportEvent::Drilled(_)) if !matches!(job.target, Target::Widget(..)) => Outcome::Ignored(Ignored::NotNow),
            (Exporting::Configuring { job, preview, .. }, ExportEvent::Drilled(drill)) => {
                if job.framed.drill == drill {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                if let Some(drawn) = drill.as_ref().and_then(|drill| drill.drawn.clone())
                    && let Some(id) = job.framed.board.tiles.first().map(Tile::id)
                {
                    *job.framed.board = job.framed.board.changed(id, drawn);
                }
                job.framed.drill = drill;
                self.rendering_hour = None;
                *preview = Preview::Stale;
                Outcome::none()
            }
            (Exporting::Configuring { job, preview, .. }, ExportEvent::Camera(camera)) => {
                if *job.framed.camera == camera {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                *job.framed.camera = camera;
                self.rendering_hour = None;
                *preview = Preview::Stale;
                Outcome::none()
            }
            (Exporting::Configuring { job, preview, .. }, ExportEvent::Board(board)) => {
                if job.framed.board == board {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                job.framed.board = board;
                self.selected = self.selected.filter(|id| job.shows(*id));
                self.rendering_hour = None;
                *preview = Preview::Stale;
                Outcome::none()
            }
            (Exporting::Configuring { job, .. }, ExportEvent::Select(chosen)) => {
                if chosen.is_some_and(|id| !job.framed.board.holds(id)) {
                    return Outcome::refuse(crate::pages::NO_WIDGET);
                }
                if self.selected == chosen {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.selected = chosen;
                Outcome::none()
            }
            (Exporting::Configuring { job, .. }, ExportEvent::Placed(place)) => {
                if job.framed.place.is_some() {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                (job.framed.place, job.framed.opened) = (Some(place), Some(place));
                Outcome::none()
            }
            (Exporting::Configuring { job, preview, .. }, ExportEvent::Seek(hour)) => {
                let had_pending = job.framed.pending.is_some();
                if job.config.output == Output::Picture {
                    let at = f64::from(hour.clamp(job.extent.first, job.extent.last));
                    if job.config.at == at && !had_pending {
                        return Outcome::Ignored(Ignored::Unchanged);
                    }
                    job.config.at = at;
                    job.framed.preview = None;
                } else {
                    let hour = hour.clamp(job.config.from, job.config.to);
                    if job.framed.preview == Some(hour) && !had_pending {
                        return Outcome::Ignored(Ignored::Unchanged);
                    }
                    job.framed.preview = Some(hour);
                }
                job.framed.pending = None;
                if had_pending || !matches!(preview, Preview::Rendering(_)) {
                    self.rendering_hour = None;
                    *preview = Preview::Stale;
                }
                Outcome::none()
            }
            (Exporting::Configuring { job, preview, .. }, ExportEvent::Frame(place)) => {
                if job.framed.camera.mode != CameraMode::Scripted {
                    return Outcome::Ignored(Ignored::NotNow);
                }
                let hour = job.preview_hour();
                if !job.framed.camera.reframe(hour, place) {
                    job.framed.pending = Some(place);
                }
                self.rendering_hour = None;
                *preview = Preview::Stale;
                Outcome::none()
            }
            (Exporting::Configuring { job, preview, .. }, ExportEvent::Refix(place)) => {
                if job.framed.camera.mode != CameraMode::Fixed {
                    return Outcome::Ignored(Ignored::NotNow);
                }
                let crop = job.default_crop();
                if job.framed.place == Some(place) && job.config.crop == crop {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                (job.framed.place, job.config.crop) = (Some(place), crop);
                self.rendering_hour = None;
                *preview = Preview::Stale;
                Outcome::none()
            }
            (Exporting::Configuring { job, preview, .. }, ExportEvent::ResetFraming) => {
                let before = job.clone();
                match job.framed.camera.mode {
                    CameraMode::Fixed => {
                        job.config.crop = job.default_crop();
                        job.framed.place = job.framed.opened.or(job.framed.place);
                    }
                    CameraMode::Scripted => {
                        let hour = job.preview_hour();
                        if job.framed.pending.take().is_none()
                            && let Some(opened) = job.framed.opened.or(job.framed.place)
                        {
                            job.framed.camera.reframe(hour, opened);
                        }
                    }
                    CameraMode::Follow => job.framed.camera.zoom = 1.0,
                }
                if *job == before {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.rendering_hour = None;
                *preview = Preview::Stale;
                Outcome::none()
            }
            (Exporting::Configuring { job, .. }, ExportEvent::Reframe(gesture)) => {
                if !job.map() {
                    return Outcome::Ignored(Ignored::NotNow);
                }
                Outcome::one(ExportEffect::Reframe { gesture: Box::new(gesture), job: Box::new(job.clone()) })
            }
            (Exporting::Configuring { job, .. }, ExportEvent::Destination(path)) => match destination_for(&path, job.config.output) {
                Ok(path) if job.destination.as_ref() == Some(&path) => Outcome::Ignored(Ignored::Unchanged),
                Ok(path) => {
                    job.destination = Some(path);
                    Outcome::none()
                }
                Err(refusal) => Outcome::Refused(refusal),
            },
            (Exporting::Configuring { job, .. }, ExportEvent::Viewport(viewport)) => {
                if job.framed.viewport == Some(viewport) {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                if viewport.contains(&0) {
                    return Outcome::refuse(NO_VIEW_SIZE);
                }
                job.framed.viewport = Some(viewport);
                Outcome::none()
            }
            (Exporting::Configuring { job, preview, .. }, ExportEvent::Preview) => {
                let token = self.mint.next();
                self.rendering_hour = Some(job.preview_hour());
                *preview = Preview::Rendering(token);
                Outcome::one(ExportEffect::RenderPreview { token, job: Box::new(job.clone()) })
            }
            (Exporting::Configuring { preview, .. }, ExportEvent::PreviewShown { token } | ExportEvent::PreviewFailed { token, .. })
                if preview.rendering() != Some(token) =>
            {
                Outcome::Ignored(Ignored::Stale)
            }
            (Exporting::Configuring { picking, .. }, ExportEvent::Picked { token, .. }) if *picking != Some(token) => Outcome::Ignored(Ignored::Stale),
            (Exporting::Configuring { job, preview, .. }, ExportEvent::PreviewShown { .. }) => {
                if matches!(preview, Preview::Rendering(_)) && self.rendering_hour != Some(job.preview_hour()) {
                    let token = self.mint.next();
                    self.rendering_hour = Some(job.preview_hour());
                    *preview = Preview::Rendering(token);
                    return Outcome::one(ExportEffect::RenderPreview { token, job: Box::new(job.clone()) });
                }
                self.rendering_hour = None;
                *preview = Preview::Shown;
                Outcome::none()
            }
            (Exporting::Configuring { job, preview, .. }, ExportEvent::PreviewFailed { why, .. }) => {
                if matches!(preview, Preview::Rendering(_)) && self.rendering_hour != Some(job.preview_hour()) {
                    let token = self.mint.next();
                    self.rendering_hour = Some(job.preview_hour());
                    *preview = Preview::Rendering(token);
                    return Outcome::one(ExportEffect::RenderPreview { token, job: Box::new(job.clone()) });
                }
                self.rendering_hour = None;
                *preview = Preview::Failed(why);
                Outcome::none()
            }
            (Exporting::Configuring { picking: Some(_), .. }, ExportEvent::Start) => Outcome::Ignored(Ignored::NotNow),
            (Exporting::Configuring { job, picking, .. }, ExportEvent::Start) => {
                if let Err(refusal) = job.config.check(job.extent) {
                    return Outcome::Refused(refusal);
                }
                if let Some(why) = job.framed.camera.refusal() {
                    return Outcome::refuse(why);
                }
                if job.destination.is_none() {
                    let token = self.mint.next();
                    *picking = Some(token);
                    return Outcome::one(ExportEffect::Pick { token, name: job.name(), output: job.config.output });
                }
                let job = job.clone();
                self.start(job)
            }
            (Exporting::Configuring { picking, .. }, ExportEvent::Picked { path: None, .. }) => {
                *picking = None;
                Outcome::none()
            }
            (Exporting::Configuring { job, picking, .. }, ExportEvent::Picked { path: Some(path), .. }) => {
                *picking = None;
                let path = match destination_for(&path, job.config.output) {
                    Ok(path) => path,
                    Err(why) => return Outcome::Refused(why),
                };
                job.destination = Some(path);
                let job = job.clone();
                self.start(job)
            }
            (Exporting::Running { progress, .. }, ExportEvent::Progress { progress: next, .. }) => {
                if *progress == next {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                *progress = next;
                Outcome::none()
            }
            (Exporting::Running { job, .. } | Exporting::Saving { job, .. }, ExportEvent::Finished { output, warnings, bytes, size, .. }) => {
                self.state = Exporting::Done { job: job.clone(), output, warnings, bytes, size };
                Outcome::none()
            }
            (Exporting::Running { job, token, .. } | Exporting::Saving { job, token }, ExportEvent::NotFinished { why, partial, .. }) => {
                self.behind = false;
                self.state = Exporting::Failed { job: job.clone(), why, partial, token: *token };
                Outcome::none()
            }
            (Exporting::Running { job, token, .. }, ExportEvent::Cancel) => {
                let effect = ExportEffect::Cancel { token: *token };
                self.behind = false;
                self.state = Exporting::Cancelled { job: job.clone() };
                Outcome::one(effect)
            }
            (Exporting::Failed { job, .. } | Exporting::Cancelled { job }, ExportEvent::Retry) => {
                let job = job.clone();
                let mut effects = self.leave_failed(Exporting::Idle).effects();
                effects.extend(self.start(job).effects());
                Outcome::Applied(effects)
            }
            (Exporting::Failed { job, partial: Some(_), token, .. }, ExportEvent::SavePartial) => {
                let (job, token) = (job.clone(), *token);
                self.state = Exporting::Saving { job: job.clone(), token };
                Outcome::one(ExportEffect::SavePartial { token, job: Box::new(job) })
            }
            (Exporting::Done { output, .. }, ExportEvent::Reveal) => Outcome::one(ExportEffect::Reveal { path: output.clone() }),
            (Exporting::Done { output, .. }, ExportEvent::OpenFile) => Outcome::one(ExportEffect::Open { path: output.clone() }),
            (Exporting::Done { output, .. }, ExportEvent::CopyFile) => Outcome::one(ExportEffect::Copy { path: output.clone() }),
            (Exporting::Done { job, .. } | Exporting::Failed { job, .. } | Exporting::Cancelled { job }, ExportEvent::Another) => {
                self.behind = false;
                let job = Job { destination: None, ..job.clone() };
                self.leave_failed(Exporting::Configuring { job, preview: Preview::Stale, picking: None })
            }
            (Exporting::Configuring { .. } | Exporting::Done { .. } | Exporting::Failed { .. } | Exporting::Cancelled { .. } | Exporting::Saving { .. }, ExportEvent::Dismiss) => {
                self.behind = false;
                self.leave_failed(Exporting::Idle)
            }
            (Exporting::Running { .. }, ExportEvent::Hide) => self.set_behind(true),
            (Exporting::Running { .. } | Exporting::Done { .. }, ExportEvent::Show) => self.set_behind(false),
            (Exporting::Configuring { job, .. }, ExportEvent::Closed(recording)) if job.recording == recording => {
                self.rendering_hour = None;
                self.state = Exporting::Idle;
                Outcome::none()
            }
            _ => Outcome::Ignored(Ignored::NotNow),
        }
    }
}

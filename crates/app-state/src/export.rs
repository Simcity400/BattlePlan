use std::path::{Path, PathBuf};
use std::sync::Arc;

use playback_clock::Extent;

use serde::{Deserialize, Serialize};
use widget_data::format::{grouped, percent_text};

use crate::layout::{PageId, Placement, PlacementId, Reads};
use crate::machine::{table, Event, Ignored, Kind, Machine, Mint, Outcome, Refusal, Token, Transition};
use crate::map::Place;
use crate::session::{Campaigns, Joins, Recording, RecordingId, Role};

pub const BUSY: &str = "Another video export is already running. Wait for it to finish or cancel it first.";
pub const TOO_LARGE: &str = "Sizes go up to 2160p (3840 × 2160)";
pub const LONG_SIDE: u32 = 3840;
pub const SHORT_SIDE: u32 = 2160;
pub const DEFAULT_SIZE: [u32; 2] = [1920, 1080];
pub const DEFAULT_LENGTH: f64 = 60.0;
pub const MIN_DEFAULT_SPEED: f64 = 1.0;
pub const SIZE_LIMIT_INVALID: &str = "Choose a size above 0 MB.";
pub const MAP_INTERFACE_HELD: &str = "The game's map interface goes up to 300%";
pub const MAP_INTERFACE: std::ops::RangeInclusive<f32> = 0.5..=3.0;
pub const INTERFACE_STEPS: [u16; 4] = [75, 125, 150, 200];
pub const TALL_LAYOUT_WIDTH: f32 = 390.0;
pub const DEFAULT_WIDGETS: usize = 2;
pub const MIXED_CAMPAIGNS: &str = "An export can show one campaign at a time. Export the widgets separately or choose widgets from the same campaign.";
pub const SQUARE_LAYOUT_WIDTH: f32 = 540.0;
pub const BESIDE_SHARE: f32 = 1.0 / 3.0;
pub const BELOW_SHARE: f32 = 0.42;
pub const STAMP_SHARE: f32 = 0.12;
pub const FRAMING_SLACK: f32 = 1e-3;
pub const CORNER_SHARE: f32 = 0.3;
pub const TALL_WIDGETS: &str = "A 9:16 frame holds three widgets";
pub const SQUARE_WIDGETS: &str = "A 1:1 frame holds four widgets";
pub const CHOOSE_A_UNIT: &str = "Choose a unit to follow";
pub const CHOOSE_A_COUNTRY: &str = "Choose a country to follow";
pub const LOOP_FPS: [u32; 4] = [10, 15, 20, 25];
pub const SIZE_LIMITS: [f64; 2] = [20.0, 50.0];
pub const WHEEL_PIXELS_PER_LINE: f32 = 50.0;
pub type PixelSize = [u32; 2];
pub type FramePoint = [f32; 2];
pub const THUMB_SIZE: PixelSize = [120, 68];

impl Job {
    pub fn thumb(&self, framing: &KeyFraming) -> Job {
        let [width, height] = THUMB_SIZE;
        let config = ExportConfig { output: Output::Picture, at: f64::from(framing.hour), width, height, crop: Crop::FULL, date_stamp: false, size_limit: None, ..self.config };
        let camera = CameraSpec { mode: CameraMode::Fixed, ..(*self.framed.camera).clone() };
        let framed = Framed { place: Some(framing.place), camera: Box::new(camera), layout: Box::default(), preview: None, pending: None, ..self.framed.clone() };
        Job { config, framed, ..self.clone() }
    }
}
pub const LOOP_FPS_CHOICES: &str = "a loop frame rate of 10, 15, 20 or 25";
pub const DEFAULT_LOOP_SECONDS: f64 = 6.0;
pub const DEFAULT_LOOP_SIZE: [u32; 2] = [480, 480];
pub const CROP_MIN: f32 = 0.05;
pub const CUT_SECONDS: std::ops::RangeInclusive<f64> = 0.25..=5.0;
pub const PREVIEW_BOUND: [u32; 2] = [1280, 720];
pub const BAD_CROP: &str = "The crop must lie inside the map's frame.";
pub const NO_VIEW_SIZE: &str = "The shown view has no size.";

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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
            Shape::View => "View",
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

    pub fn aspect(self, viewport: Option<[u32; 2]>) -> Option<f32> {
        match self {
            Shape::View => viewport.filter(|view| !view.contains(&0)).map(|[width, height]| width as f32 / height as f32),
            Shape::Wide => Some(16.0 / 9.0),
            Shape::Tall => Some(9.0 / 16.0),
            Shape::Square => Some(1.0),
        }
    }

    pub fn reflow_base(self) -> f32 {
        match self {
            Shape::View | Shape::Wide => 1.0,
            Shape::Tall => 1080.0 / TALL_LAYOUT_WIDTH,
            Shape::Square => 1080.0 / SQUARE_LAYOUT_WIDTH,
        }
    }

    pub fn widget_limit(self) -> Option<(usize, &'static str)> {
        match self {
            Shape::Tall => Some((3, TALL_WIDGETS)),
            Shape::Square => Some((4, SQUARE_WIDGETS)),
            Shape::View | Shape::Wide => None,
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

pub fn widget_scale(shape: Shape, size: [u32; 2], interface: InterfaceScale) -> f32 {
    shape.reflow_base() * auto_scale(size) * interface.factor()
}

pub fn layout_width(shape: Shape, size: [u32; 2], interface: InterfaceScale) -> f32 {
    size[0] as f32 / widget_scale(shape, size, interface)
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

    pub fn reframe(&mut self, hour: i32, place: Place) -> bool {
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Template {
    #[default]
    MapOnly,
    Beside,
    TwoBeside,
    Corner,
    TwoCorners,
}

impl Template {
    pub const ALL: [Template; 5] = [Template::MapOnly, Template::Beside, Template::TwoBeside, Template::Corner, Template::TwoCorners];

    pub fn slots(self) -> usize {
        match self {
            Template::MapOnly => 0,
            Template::Beside | Template::Corner => 1,
            Template::TwoBeside | Template::TwoCorners => 2,
        }
    }

    pub fn label(self, shape: Shape) -> &'static str {
        match (self, shape) {
            (Template::MapOnly, _) => "Map Only",
            (Template::Beside, Shape::Tall) => "Below",
            (Template::Beside, _) => "Beside",
            (Template::TwoBeside, Shape::Tall) => "Two Below",
            (Template::TwoBeside, _) => "Two Beside",
            (Template::Corner, _) => "Corner",
            (Template::TwoCorners, _) => "Two Corners",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Corner {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LayoutSpec {
    pub template: Template,
    pub slots: Vec<Option<(PageId, PlacementId)>>,
    pub corner: Corner,
    #[serde(default)]
    pub widgets: Vec<PlacementId>,
    #[serde(default)]
    pub placed: Vec<Option<Placed>>,
}

pub const MIN_PLACED: f32 = 0.12;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placed {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Placed {
    pub fn of(rect: crate::layout::Rect, size: [u32; 2]) -> Self {
        let [width, height] = [size[0].max(1) as f32, size[1].max(1) as f32];
        Placed { x: rect.x / width, y: rect.y / height, w: rect.w / width, h: rect.h / height }
    }

    pub fn clamped(self) -> Self {
        let (w, h) = (self.w.clamp(MIN_PLACED, 1.0), self.h.clamp(MIN_PLACED, 1.0));
        Placed { x: self.x.clamp(0.0, 1.0 - w), y: self.y.clamp(0.0, 1.0 - h), w, h }
    }

    pub fn moved(self, by: [f32; 2]) -> Self {
        Placed { x: self.x + by[0], y: self.y + by[1], ..self }.clamped()
    }

    pub fn resized(self, by: [f32; 2]) -> Self {
        let (w, h) = ((self.w + by[0]).clamp(MIN_PLACED, 1.0 - self.x), (self.h + by[1]).clamp(MIN_PLACED, 1.0 - self.y));
        Placed { w, h, ..self }.clamped()
    }

    pub fn rect(self, size: [u32; 2]) -> crate::layout::Rect {
        let [width, height] = [size[0] as f32, size[1] as f32];
        crate::layout::Rect { x: (self.x * width).round(), y: (self.y * height).round(), w: (self.w * width).round(), h: (self.h * height).round() }
    }
}

impl LayoutSpec {
    pub fn with_template(&self, template: Template) -> Self {
        LayoutSpec { template, placed: Vec::new(), ..self.clone() }
    }

    pub fn place(&self, slot: usize, placed: Placed) -> Self {
        let mut next = self.clone();
        if next.placed.len() <= slot {
            next.placed.resize(slot + 1, None);
        }
        next.placed[slot] = Some(placed.clamped());
        next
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Regions {
    pub map: crate::layout::Rect,
    pub widgets: [Option<crate::layout::Rect>; 2],
    pub stamp_left: bool,
}

pub fn regions(layout: &LayoutSpec, shape: Shape, size: [u32; 2]) -> Regions {
    use crate::layout::Rect;
    let [width, height] = [size[0] as f32, size[1] as f32];
    let whole = Rect { x: 0.0, y: 0.0, w: width, h: height };
    let split = |count: usize| -> Regions {
        let place = |at: usize| -> Rect {
            if shape == Shape::Tall {
                let band = (height * BELOW_SHARE).round();
                let each = band / count as f32;
                Rect { x: 0.0, y: height - band + each * at as f32, w: width, h: each }
            } else {
                let column = (width * BESIDE_SHARE).round();
                let each = height / count as f32;
                Rect { x: width - column, y: each * at as f32, w: column, h: each }
            }
        };
        let map = if shape == Shape::Tall { Rect { h: height - (height * BELOW_SHARE).round(), ..whole } } else { Rect { w: width - (width * BESIDE_SHARE).round(), ..whole } };
        Regions { map, widgets: [Some(place(0)), (count > 1).then(|| place(1))], stamp_left: false }
    };
    let corner = |at: Corner| -> Rect {
        let (w, h) = ((width * CORNER_SHARE).round(), (height * CORNER_SHARE).round());
        let x = if matches!(at, Corner::TopLeft | Corner::BottomLeft) { 0.0 } else { width - w };
        let y = if matches!(at, Corner::TopLeft | Corner::TopRight) { 0.0 } else { height - h };
        Rect { x, y, w, h }
    };
    let mut drawn = match layout.template {
        Template::MapOnly => Regions { map: whole, widgets: [None, None], stamp_left: false },
        Template::Beside => split(1),
        Template::TwoBeside => split(2),
        Template::Corner => Regions { map: whole, widgets: [Some(corner(layout.corner)), None], stamp_left: layout.corner == Corner::BottomRight },
        Template::TwoCorners => Regions { map: whole, widgets: [Some(corner(Corner::TopLeft)), Some(corner(Corner::TopRight))], stamp_left: false },
    };
    for (at, widget) in drawn.widgets.iter_mut().enumerate() {
        if let (Some(rect), Some(Some(placed))) = (widget.as_mut(), layout.placed.get(at)) {
            *rect = placed.rect(size);
        }
    }
    let stamp = Rect { x: width * (1.0 - STAMP_SHARE), y: height * (1.0 - STAMP_SHARE), w: width * STAMP_SHARE, h: height * STAMP_SHARE };
    let overlaps = |rect: &Rect| rect.x < stamp.x + stamp.w && stamp.x < rect.x + rect.w && rect.y < stamp.y + stamp.h && stamp.y < rect.y + rect.h;
    drawn.stamp_left = drawn.widgets.iter().flatten().any(overlaps);
    drawn
}

pub fn toggle_widget(chosen: &[PlacementId], order: &[PlacementId], widget: PlacementId, shape: Shape) -> Result<Vec<PlacementId>, &'static str> {
    if chosen.contains(&widget) {
        return Ok(chosen.iter().copied().filter(|held| *held != widget).collect());
    }
    if let Some((most, why)) = shape.widget_limit()
        && chosen.len() >= most
    {
        return Err(why);
    }
    Ok(order.iter().copied().filter(|held| *held == widget || chosen.contains(held)).collect())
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
    pub layout: Box<LayoutSpec>,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Framing {
    FullPage,
    Viewport,
    Portrait,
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
            Seam::StartEqualsEnd => "Start Equals End",
            Seam::PingPong => "Ping-Pong",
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
    pub framing: Framing,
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
    pub fn at_playhead(extent: Extent, playhead: i32) -> Self {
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
            framing: Framing::Viewport,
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
        if looped && loop_changed {
            [next.width, next.height] = DEFAULT_LOOP_SIZE;
            next.shape = Shape::Square;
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

pub fn page_widgets<'a>(placements: &'a [Placement], wanted: &[PlacementId], shape: Shape) -> Vec<&'a Placement> {
    let mut order: Vec<_> = placements.iter().collect();
    order.sort_by_key(|p| (p.cell.y, p.cell.x, p.id));
    if let Some((most, _)) = shape.widget_limit() {
        if wanted.is_empty() {
            order.truncate(DEFAULT_WIDGETS);
        } else {
            order.retain(|p| wanted.contains(&p.id));
        }
        order.truncate(most);
    }
    order
}

impl Job {
    pub fn widget<'a>(&'a self, placements: &'a [Placement], id: PlacementId) -> Option<&'a Placement> {
        self.framed.drill.as_ref().and_then(|drill| drill.drawn.as_ref()).or_else(|| placements.iter().find(|placement| placement.id == id))
    }

    pub fn source_role(&self, pages: &crate::pages::Pages, shown: Role) -> Result<Role, &'static str> {
        fn single(mut roles: impl Iterator<Item = Role>, shown: Role) -> Result<Role, &'static str> {
            let first = roles.next().unwrap_or(shown);
            roles.all(|other| other == first).then_some(first).ok_or(MIXED_CAMPAIGNS)
        }

        let layout = &self.framed.layout;
        let role = |placement: &Placement| match placement.reads {
            Reads::Shown => shown,
            Reads::Role(role) => role,
        };
        let widget = |page: &PageId, id: PlacementId| {
            pages.placements_of(page)?.iter().find(|p| p.id == id).map(role)
        };
        match &self.target {
            Target::Widget(page, id) => Ok(widget(page, *id).unwrap_or(shown)),
            Target::Map => {
                let slots = layout.slots.iter().take(layout.template.slots()).flatten();
                single(std::iter::once(shown).chain(slots.filter_map(|(page, id)| widget(page, *id))), shown)
            }
            Target::Page(page) => {
                let places = pages.placements_of(page).unwrap_or_default();
                if self.config.shape.widget_limit().is_none() {
                    return single(places.iter().map(role), shown);
                }
                let chosen = page_widgets(places, &layout.widgets, self.config.shape);
                single(chosen.into_iter().map(role), shown)
            }
        }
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
        self.framed.preview.unwrap_or_else(|| self.config.first_hour())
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

    pub fn whole(&self) -> Job {
        let [width, height] = within(self.source(), PREVIEW_BOUND);
        Job { config: ExportConfig { crop: Crop::FULL, width, height, ..self.config }, ..self.clone() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Preview {
    Stale,
    Rendering(Token),
    RenderingWhole(Token),
    Shown,
    Whole,
    Failed(String),
}

impl Preview {
    pub fn rendering(&self) -> Option<Token> {
        match self {
            Preview::Rendering(token) | Preview::RenderingWhole(token) => Some(*token),
            Preview::Stale | Preview::Shown | Preview::Whole | Preview::Failed(_) => None,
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
    Done { job: Job, output: PathBuf, warnings: Vec<String> },
    Failed { job: Job, why: String, partial: Option<i32>, token: Token },
    Saving { job: Job, token: Token },
    Cancelled { job: Job },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Export {
    state: Exporting,
    mint: Mint,
    behind: bool,
    advanced: bool,
    rendering_hour: Option<i32>,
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
    Layout(LayoutSpec),
    Widgets(Vec<PlacementId>),
    Seek(i32),
    Frame(Place),
    Refix(Place),
    ResetFraming,
    Reframe(Gesture),
    Advanced(bool),
    Destination(PathBuf),
    Viewport([u32; 2]),
    Preview,
    PreviewWhole,
    PreviewShown { token: Token },
    PreviewFailed { token: Token, why: String },
    Start,
    Picked { token: Token, path: Option<PathBuf> },
    Progress { token: Token, progress: Progress },
    Finished { token: Token, output: PathBuf, warnings: Vec<String> },
    NotFinished { token: Token, why: String, partial: Option<i32> },
    Cancel,
    Retry,
    SavePartial,
    Reveal,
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
    Reframe { gesture: Box<Gesture>, job: Box<Job> },
}

impl Kind for ExportEvent {
    fn kind(&self) -> &'static str {
        match self {
            ExportEvent::Configure { .. } => "configure",
            ExportEvent::Moved { .. } => "moved",
            ExportEvent::Edit(_) => "edit",
            ExportEvent::Drilled(_) => "drilled",
            ExportEvent::Camera(_) => "camera",
            ExportEvent::Layout(_) => "layout",
            ExportEvent::Widgets(_) => "widgets",
            ExportEvent::Seek(_) => "seek",
            ExportEvent::Frame(_) => "frame",
            ExportEvent::Refix(_) => "refix",
            ExportEvent::ResetFraming => "reset-framing",
            ExportEvent::Reframe(_) => "reframe",
            ExportEvent::Advanced(_) => "advanced",
            ExportEvent::Destination(_) => "destination",
            ExportEvent::Viewport(_) => "viewport",
            ExportEvent::Preview => "preview",
            ExportEvent::PreviewWhole => "preview-whole",
            ExportEvent::PreviewShown { .. } => "preview-shown",
            ExportEvent::PreviewFailed { .. } => "preview-failed",
            ExportEvent::Start => "start",
            ExportEvent::Picked { .. } => "picked",
            ExportEvent::Progress { .. } => "progress",
            ExportEvent::Finished { .. } => "finished",
            ExportEvent::NotFinished { .. } => "not-finished",
            ExportEvent::Cancel => "cancel",
            ExportEvent::Retry => "retry",
            ExportEvent::SavePartial => "save-partial",
            ExportEvent::Reveal => "reveal",
            ExportEvent::Dismiss => "dismiss",
            ExportEvent::Hide => "hide",
            ExportEvent::Show => "show",
            ExportEvent::Closed(_) => "closed",
        }
    }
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

impl Kind for ExportEffect {
    fn kind(&self) -> &'static str {
        match self {
            ExportEffect::RenderPreview { .. } => "render-preview",
            ExportEffect::Pick { .. } => "pick",
            ExportEffect::Start { .. } => "start",
            ExportEffect::Cancel { .. } => "cancel",
            ExportEffect::SavePartial { .. } => "save-partial",
            ExportEffect::Forget { .. } => "forget",
            ExportEffect::Reveal { .. } => "reveal",
            ExportEffect::Reframe { .. } => "reframe",
        }
    }
}

impl Default for Export {
    fn default() -> Self {
        Export { state: Exporting::Idle, mint: Mint::default(), behind: false, advanced: false, rendering_hour: None }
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

    pub fn advanced(&self) -> bool {
        self.advanced
    }

    fn start(&mut self, job: Job) -> Outcome<ExportEffect> {
        let job = Job { framed: Framed { preview: None, pending: None, ..job.framed }, ..job };
        let token = self.mint.next();
        self.rendering_hour = None;
        self.state = Exporting::Running { job: job.clone(), token, progress: Progress { hour: job.config.first_hour(), ..Progress::default() } };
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

    const TABLE: &'static [Transition] = table! {
        "idle", "configure" => "configuring";
        "configuring", "configure" => "configuring";
        "done", "configure" => "configuring";
        "failed", "configure" => "configuring";
        "failed", "configure" => "configuring" ["forget"];
        "cancelled", "configure" => "configuring";
        "configuring", "edit" => "configuring";
        "configuring", "drilled" => "configuring";
        "configuring", "camera" => "configuring";
        "configuring", "layout" => "configuring";
        "configuring", "widgets" => "configuring";
        "configuring", "seek" => "configuring";
        "configuring", "frame" => "configuring";
        "configuring", "refix" => "configuring";
        "configuring", "reset-framing" => "configuring";
        "configuring", "reframe" => "configuring" ["reframe"];
        "configuring", "advanced" => "configuring";
        "idle", "advanced" => "idle";
        "configuring", "destination" => "configuring";
        "configuring", "viewport" => "configuring";
        "configuring", "preview" => "configuring" ["render-preview"];
        "configuring", "preview-whole" => "configuring" ["render-preview"];
        "configuring", "preview-shown" => "configuring";
        "configuring", "preview-shown" => "configuring" ["render-preview"];
        "configuring", "preview-failed" => "configuring";
        "configuring", "preview-failed" => "configuring" ["render-preview"];
        "configuring", "start" => "configuring" ["pick"];
        "configuring", "start" => "running" ["start"];
        "configuring", "picked" => "configuring";
        "configuring", "picked" => "running" ["start"];
        "running", "progress" => "running";
        "running", "finished" => "done";
        "running", "not-finished" => "failed";
        "running", "cancel" => "cancelled" ["cancel"];
        "failed", "retry" => "running" ["start"];
        "failed", "retry" => "running" ["forget", "start"];
        "cancelled", "retry" => "running" ["start"];
        "failed", "save-partial" => "saving" ["save-partial"];
        "saving", "finished" => "done";
        "saving", "not-finished" => "failed";
        "done", "reveal" => "done" ["reveal"];
        "configuring", "dismiss" => "idle";
        "done", "dismiss" => "idle";
        "failed", "dismiss" => "idle";
        "failed", "dismiss" => "idle" ["forget"];
        "cancelled", "dismiss" => "idle";
        "saving", "dismiss" => "idle";
        "running", "hide" => "running";
        "running", "show" => "running";
        "done", "show" => "done";
        "configuring", "closed" => "idle";
        "configuring", "moved" => "configuring";
    };
    const RESTING: &'static [&'static str] = &["idle", "configuring", "done", "failed", "cancelled"];

    fn step(&mut self, event: ExportEvent) -> Outcome<ExportEffect> {
        if let Some(token) = event.reply() {
            if !self.awaiting().contains(&token) {
                return Outcome::Ignored(Ignored::Stale);
            }
        }
        match (&mut self.state, event) {
            (Exporting::Running { .. } | Exporting::Saving { .. }, ExportEvent::Configure { .. }) => Outcome::refuse(BUSY),
            (_, ExportEvent::Configure { recording, branch, extent, target, framed }) => {
                self.behind = false;
                let framed = Framed { opened: framed.opened.or(framed.place), ..framed };
                let job = Job { recording, branch, extent, target, config: ExportConfig::opening(extent, framed.hour, framed.span), destination: None, framed };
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
                    job.framed.preview = None;
                    job.framed.pending = None;
                    job.framed.camera.choose_country(None, None);
                    job.framed.camera.unit = None;
                }
                job.framed.map = map;
                self.rendering_hour = None;
                *preview = Preview::Stale;
                *picking = None;
                Outcome::none()
            }
            (Exporting::Configuring { job, preview, .. }, ExportEvent::Edit(config)) => {
                let config = job.config.edited(config);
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
                    job.framed.preview = None;
                    job.framed.pending = None;
                } else if config.output.moving() && (config.from, config.to) != (job.config.from, job.config.to) {
                    job.framed.preview = job.framed.preview.map(|hour| hour.clamp(config.from, config.to));
                    job.framed.pending = None;
                }
                let crop_only = ExportConfig { crop: config.crop, ..job.config } == config;
                job.config = config;
                if !(crop_only && *preview == Preview::Whole) {
                    self.rendering_hour = None;
                    *preview = Preview::Stale;
                }
                Outcome::none()
            }
            (Exporting::Configuring { job, .. }, ExportEvent::Drilled(_)) if !matches!(job.target, Target::Widget(..)) => Outcome::Ignored(Ignored::NotNow),
            (Exporting::Configuring { job, preview, .. }, ExportEvent::Drilled(drill)) => {
                if job.framed.drill == drill {
                    return Outcome::Ignored(Ignored::Unchanged);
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
            (Exporting::Configuring { job, preview, .. }, ExportEvent::Layout(layout)) => {
                if *job.framed.layout == layout {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                *job.framed.layout = layout;
                self.rendering_hour = None;
                *preview = Preview::Stale;
                Outcome::none()
            }
            (Exporting::Configuring { job, preview, .. }, ExportEvent::Widgets(widgets)) => {
                if job.framed.layout.widgets == widgets {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                if let Some((most, why)) = job.config.shape.widget_limit()
                    && widgets.len() > most
                {
                    return Outcome::refuse(why);
                }
                job.framed.layout.widgets = widgets;
                self.rendering_hour = None;
                *preview = Preview::Stale;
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
                if !matches!(job.target, Target::Map) {
                    return Outcome::Ignored(Ignored::NotNow);
                }
                Outcome::one(ExportEffect::Reframe { gesture: Box::new(gesture), job: Box::new(job.clone()) })
            }
            (Exporting::Idle | Exporting::Configuring { .. }, ExportEvent::Advanced(open)) => {
                if self.advanced == open {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.advanced = open;
                Outcome::none()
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
            (Exporting::Configuring { job, preview, .. }, ExportEvent::PreviewWhole) => {
                let token = self.mint.next();
                self.rendering_hour = None;
                *preview = Preview::RenderingWhole(token);
                Outcome::one(ExportEffect::RenderPreview { token, job: Box::new(job.whole()) })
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
                *preview = if matches!(preview, Preview::RenderingWhole(_)) { Preview::Whole } else { Preview::Shown };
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
                let Ok(path) = destination_for(&path, job.config.output) else { return Outcome::none() };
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
            (Exporting::Running { job, .. } | Exporting::Saving { job, .. }, ExportEvent::Finished { output, warnings, .. }) => {
                self.state = Exporting::Done { job: job.clone(), output, warnings };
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
            Exporting::Configuring { preview: Preview::Rendering(token) | Preview::RenderingWhole(token), picking, .. } => std::iter::once(*token).chain(*picking).collect(),
            Exporting::Configuring { picking: Some(token), .. } | Exporting::Running { token, .. } | Exporting::Saving { token, .. } => vec![*token],
            _ => Vec::new(),
        }
    }
}

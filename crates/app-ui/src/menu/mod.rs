pub mod build;
pub mod controls;
pub mod host;
pub mod layout;
pub mod modal;
pub mod paint;
pub mod toast;

use std::sync::Arc;

use egui::Id;
use scene_marks::{Rect, TextMeasure};
use scene_style::{ColourRole, TypeRole};
use widget_core::art::Art;

use crate::components::{Kind as ButtonKind, Kit};
use crate::icons::Icon;

pub use build::Menu;
pub use host::{Surface, popover, sheets, surface};
pub use modal::{Modal, modal};
pub use layout::{Laid, Placed, lay_out};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lines {
    One,
    Wrap(usize),
    Counts(usize, ColourRole),
    Path,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Row { checked: bool, danger: bool },
    Button(ButtonKind),
    Segment { selected: bool, sliding: bool },
    Ghost { danger: bool },
    Pill { open: bool },
    Field,
    TitleField,
    Refused,
    Cell { selected: bool, ring: bool, band: bool, gap: bool },
    Card { selected: bool },
    Tile { selected: bool, filled: bool },
    Search { holding: bool },
    Nav { current: bool },
    NavItem { current: bool },
    Swatch { colour: Option<scene_marks::Color> },
    KeyGroup,
    KeyField { refused: bool },
    Bare,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Live {
    pub hovered: bool,
    hover_phase: f32,
    pub pressed: bool,
    pub focused: bool,
    pub lit: bool,
    pub dim: bool,
}

impl Live {
    fn from_response(response: &egui::Response, dim: bool) -> Self {
        Self { hovered: response.hovered(), pressed: response.is_pointer_button_down_on(), focused: chrome_controls::focus::ring(response), dim, ..Self::default() }
    }

    pub fn scene(self) -> chrome_controls::scene::Live {
        chrome_controls::scene::Live { hovered: self.hovered || self.lit, pressed: self.pressed, ring: self.focused && !self.dim, held: self.dim, ..Default::default() }
    }

    fn painted(self, motion: scene_style::Motion) -> chrome_controls::scene::Live {
        let mut shown = self.scene();
        if !self.lit {
            let phase = self.hover_phase;
            shown.hover_amount = Some(if phase > 0.0 && phase < 1.0 { motion.progress(phase * motion.seconds()) } else { phase });
        }
        shown
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wire {
    pub canvas: scene_marks::Color,
    pub side: scene_marks::Color,
    pub panel: scene_marks::Color,
    pub line: scene_marks::Color,
    pub accent: scene_marks::Color,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orb {
    pub base: scene_marks::Color,
    pub glow: scene_marks::Color,
    pub tint: scene_marks::Color,
    pub dark: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Box,
    Hit { id: Id, look: Look, live: Live },
    Text { text: String, role: TypeRole, ink: ColourRole, lines: Lines, dim: bool },
    Fading { text: String, role: TypeRole, ink: ColourRole, opacity: f32 },
    Icon { icon: Icon, ink: ColourRole, dim: bool },
    Art { art: Art, radius: f32 },
    InlineArt(Art),
    Fill { role: ColourRole, radius: f32, opacity: f32 },
    Shape { fill: Option<ColourRole>, line: Option<ColourRole>, radius: f32, corners: scene_marks::Corners },
    Hatch { radius: f32 },
    Rule,
    SegmentTrack { selected: Option<usize> },
    SlidingSegment { from: egui::Rect, started: f64 },
    Switch { value: chrome_controls::Toggle, position: f32, live: Live },
    Field { placeholder: String, empty: bool, heading: bool },
    Scroll { id: Id },
    Swatch { sample: widget_core::tooltip::Swatch, radius: f32 },
    Samples { colours: Vec<scene_marks::Color> },
    Wire(Wire),
    Orb(Orb),
    Mono { text: String, ink: ColourRole, wrap: bool },
    Fade { role: ColourRole, radius: f32 },
    Spectrum { hue: Option<f32> },
    Plate { fill: Option<(ColourRole, f32)>, line: Option<(ColourRole, f32)>, width: f32, radius: f32 },
    Thumb { at: f32, live: Live },
    Keycap { lit: bool, opacity: f32 },
    Span { from: f32, to: f32, height: f32, role: ColourRole, round: bool },
    Ring { left: f32, role: ColourRole },
    Spinner { reduced: bool },
    Focus { radius: f32 },
    Line(Box<crate::frame::track::Line>),
}

impl Kind {
    pub fn hit(&self) -> Option<(Id, Look, Live)> {
        match self {
            Kind::Hit { id, look, live } => Some((*id, *look, *live)),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Node {
    pub key: Id,
    pub parent: Option<usize>,
    pub style: taffy::Style,
    pub kind: Kind,
}

#[derive(Clone, Debug)]
pub struct Sheet {
    pub id: Id,
    pub origin: (f32, f32),
    pub laid: Arc<Laid>,
    pub opacity: f32,
    pub radius: Option<scene_style::RadiusRole>,
    pub surface: scene_style::FloatingSurface,
    pub elevation: Option<scene_style::ElevationRole>,
    pub scrim: Option<Rect>,
    pub layer: egui::LayerId,
    pub page: bool,
}

impl Sheet {
    pub fn rect(&self) -> Rect {
        Rect::new(self.origin.0, self.origin.1, self.origin.0 + self.laid.size.0, self.origin.1 + self.laid.size.1)
    }
}

#[derive(Clone)]
pub struct Measure(pub Arc<dyn TextMeasure + Send + Sync>);

impl std::fmt::Debug for Measure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Measure")
    }
}

struct EguiMeasure(egui::Context);

impl TextMeasure for EguiMeasure {
    fn shape(&self, text: &str, style: &scene_style::TypeStyle, max_width: Option<f32>) -> scene_marks::ShapedText {
        let font = egui::FontId::proportional(style.size);
        let width = self.0.fonts_mut(|fonts| fonts.layout_no_wrap(text.to_owned(), font, egui::Color32::PLACEHOLDER).size().x);
        scene_marks::ShapedText { width: max_width.map_or(width, |most| width.min(most)), ascent: style.size, truncated: max_width.is_some_and(|most| width > most), ..Default::default() }
    }
}

fn measure_id() -> Id {
    Id::new("menu text measure")
}

pub fn measure_with(ctx: &egui::Context, text: Arc<dyn TextMeasure + Send + Sync>) {
    ctx.data_mut(|data| data.insert_temp(measure_id(), Measure(text)));
}

pub fn measure(ctx: &egui::Context) -> Arc<dyn TextMeasure + Send + Sync> {
    ctx.data(|data| data.get_temp::<Measure>(measure_id())).map_or_else(|| Arc::new(EguiMeasure(ctx.clone())) as Arc<dyn TextMeasure + Send + Sync>, |held| held.0)
}

fn moving_key() -> Id {
    Id::new("the interface is moving")
}

pub(crate) fn mark_moving(ctx: &egui::Context) {
    ctx.data_mut(|data| data.insert_temp(moving_key(), true));
    ctx.request_repaint();
}

pub(crate) fn take_moving(ctx: &egui::Context) -> bool {
    ctx.data_mut(|data| data.remove_temp::<bool>(moving_key())).is_some()
}

pub(crate) fn toward(ctx: &egui::Context, key: Id, on: bool, motion: scene_style::Motion, snap: bool) -> f32 {
    use crate::frame::motion::Tween;
    let goal = if on { 1.0 } else { 0.0 };
    let frame = ctx.cumulative_frame_nr();
    let dt = ctx.input(|i| i.stable_dt);
    let tween = ctx.data_mut(|data| {
        let (last, tween) = data.get_temp_mut_or_insert_with(key, || (frame, Tween::at(goal)));
        if *last != frame && tween.goal() == goal {
            tween.step(dt);
        }
        tween.aim(goal, motion, snap || last.saturating_add(1) < frame);
        *last = frame;
        *tween
    });
    if tween.moving() {
        mark_moving(ctx);
    }
    tween.value()
}

pub fn eased(ctx: &egui::Context, kit: &Kit, motion: scene_style::Motion, started: f64) -> f32 {
    let seconds = f64::from(motion.seconds());
    if kit.reduced || seconds <= 0.0 {
        return 1.0;
    }
    let elapsed = (ctx.input(|input| input.time) - started).max(0.0);
    if elapsed >= seconds {
        return 1.0;
    }
    mark_moving(ctx);
    motion.progress(elapsed as f32)
}

pub fn since<T: Clone + PartialEq + Send + Sync + 'static>(ctx: &egui::Context, key: egui::Id, value: &T) -> (f64, Option<T>) {
    let now = ctx.input(|input| input.time);
    let held = ctx.data(|data| data.get_temp::<(T, f64, Option<T>)>(key));
    match held {
        Some((was, at, before)) if was == *value => (at, before),
        Some((was, ..)) => {
            ctx.data_mut(|data| data.insert_temp(key, (value.clone(), now, Some(was.clone()))));
            (now, Some(was))
        }
        None => {
            ctx.data_mut(|data| data.insert_temp(key, (value.clone(), f64::NEG_INFINITY, None::<T>)));
            (f64::NEG_INFINITY, None)
        }
    }
}

pub(crate) fn egui_rect(r: Rect) -> egui::Rect {
    egui::Rect::from_min_max(egui::pos2(r.x0, r.y0), egui::pos2(r.x1, r.y1))
}

pub(crate) fn from_egui(r: egui::Rect) -> Rect {
    Rect::new(r.min.x, r.min.y, r.max.x, r.max.y)
}

use std::sync::OnceLock;

pub use chrome_controls::style::Overlay as Look;

#[derive(Clone, Copy, Debug)]
pub struct Slot {
    pub id: egui::Id,
    pub rect: egui::Rect,
    pub interact_rect: egui::Rect,
    pub layer: egui::LayerId,
    pub hovered: bool,
    pub hover_pos: Option<egui::Pos2>,
    pub pointer_pos: Option<egui::Pos2>,
    pub clicked: bool,
    pub dragged: bool,
    pub drag_started: bool,
    pub drag_stopped: bool,
    pub middle_dragged: bool,
    pub drag_delta: egui::Vec2,
    pub pressed_on: bool,
}

pub trait Lay {
    fn slot(&mut self, size: egui::Vec2) -> Slot;
    fn access(&mut self, id: egui::Id, bounds: egui::Rect, parent: egui::Id);
}

pub enum Shown<'a> {
    Nothing,
    Error { text: String, ink: egui::Color32 },
    Waiting { held: Option<egui::TextureId>, spinner: bool },
    Opening { spinner: bool, look: &'a Look },
    Failed { title: &'static str, error: String, look: &'a (scene_style::Tokens, scene_style::FamilyStyles), reduced: bool },
    Map(Box<Frame>),
}

pub struct Frame {
    pub rect: egui::Rect,
    pub look: Look,
    pub picture: Option<Picture>,
    pub spinner: bool,
    pub drag_box: Option<(egui::Rect, egui::Stroke)>,
    pub over: Option<Over>,
    pub cover: Option<Cover>,
    pub corner: f32,
}

pub fn top_left(corner: f32) -> egui::CornerRadius {
    egui::CornerRadius { nw: corner.round().clamp(0.0, f32::from(u8::MAX)) as u8, ..egui::CornerRadius::ZERO }
}

impl Frame {
    pub fn empty(rect: egui::Rect, look: Look) -> Self {
        Self { rect, look, picture: None, spinner: false, drag_box: None, over: None, cover: None, corner: 0.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picture {
    Map(egui::TextureId),
    Held(egui::TextureId),
}

pub struct Over {
    pub apart: Option<egui::LayerId>,
    pub points: f32,
    pub notices: Option<Notices>,
    pub hud: Option<Hud>,
}

pub struct Notices {
    pub loading: bool,
    pub diagnostics: Option<Diagnostics>,
}

pub struct Diagnostics {
    pub warned: Vec<(String, String)>,
    pub software: Option<&'static str>,
    pub lines: Vec<String>,
    pub warnings: Vec<String>,
    pub open: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hud {
    pub marker: Option<egui::Pos2>,
    pub pill: Option<Pill>,
    pub card: Option<Card>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pill {
    pub text: String,
    pub warning: bool,
    pub alpha: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub title: String,
    pub subtitle: String,
    pub metric: Option<String>,
    pub warn: bool,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub keys: Vec<Key>,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Cap(String),
    Note(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cover {
    Loading { canvas: Option<egui::Color32>, spinner: bool },
    Revealing { canvas: Option<egui::Color32>, left: f32 },
}

#[derive(Default)]
pub struct Ended {
    pub apart: Vec<egui::epaint::ClippedShape>,
    pub limits: bool,
}

pub trait Surface {
    fn turn(&mut self, ctx: &egui::Context, room: egui::Rect, lay: &mut dyn Lay) -> Shown<'_>;
    fn finish(&mut self, ctx: &egui::Context, ended: Ended);
}

pub type RunFn = fn(&egui::Context, egui::RawInput, &mut dyn Surface) -> egui::FullOutput;

static RUN: OnceLock<RunFn> = OnceLock::new();

pub fn register(run: RunFn) {
    let _ = RUN.set(run);
}

pub fn run(ctx: &egui::Context, raw: egui::RawInput, surface: &mut dyn Surface) -> egui::FullOutput {
    let run = RUN.get().expect("the map's chrome was not installed; call viewer_chrome::install()");
    run(ctx, raw, surface)
}

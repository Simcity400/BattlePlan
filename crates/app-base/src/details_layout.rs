use std::sync::Arc;

use scene_marks::{ArtSize, Build, Key, Rect};
use widget_core::ctx::Ctx;
use widget_data::tooltip::{TipValue, Tooltip};

pub const CLOSE: &str = "Close";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Title,
    Close,
    Body,
    Row(usize),
}

pub fn key(part: Part) -> Key {
    match part {
        Part::Title => Key::of("detail title"),
        Part::Close => Key::of("detail close"),
        Part::Body => Key::of("detail body"),
        Part::Row(at) => Key::of(("detail row", at)),
    }
}

pub struct Laid {
    pub build: Build,
    pub nodes: Vec<(Part, crate::access::Node)>,
    pub body: Rect,
    pub content_height: f32,
    pub scroll: f32,
    pub row_edges: Vec<f32>,
    pub wants: Vec<(Arc<str>, ArtSize)>,
}

pub fn value_text(value: &TipValue) -> (String, bool) {
    value.printed()
}

pub fn dated(facts: &Tooltip) -> Option<String> {
    facts.hour.map(widget_data::date::format_date_time)
}

pub struct Paint<'a> {
    pub title: &'a str,
    pub facts: &'a Tooltip,
    pub size: (f32, f32),
    pub scroll: f32,
    pub focus: Option<Part>,
    pub hovered: Option<Part>,
    pub linked: &'a dyn Fn(usize) -> bool,
}

pub type Painter = fn(&Paint<'_>, &Ctx<'_>) -> Laid;

static PAINTER: std::sync::OnceLock<Painter> = std::sync::OnceLock::new();

pub fn register(painter: Painter) {
    let _ = PAINTER.set(painter);
}

pub fn lay(paint: &Paint<'_>, cx: &Ctx<'_>) -> Laid {
    let painter = PAINTER.get().expect("detail facts painter was not registered; call app_details_ui::install()");
    painter(paint, cx)
}

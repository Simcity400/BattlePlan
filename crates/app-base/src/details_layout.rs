use scene_marks::{Build, Key, Rect, TextMeasure};
use scene_style::{FamilyStyles, Tokens};
use widget_data::tooltip::{TipValue, Tooltip};

pub const HEADER: f32 = app_state::details::HEADER;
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
    pub hits: Vec<(Rect, Part)>,
    pub nodes: Vec<crate::access::Node>,
    pub body: Rect,
    pub content: f32,
}

pub fn value_text(value: &TipValue) -> (String, bool) {
    match value {
        TipValue::Figure(text) | TipValue::Text(text) => (text.clone(), false),
        TipValue::Partial { figure, .. } => (figure.clone(), false),
        TipValue::NotRecorded(_) | TipValue::NotApplicable(_) => (crate::missing::DASH.to_owned(), true),
        TipValue::Pending(_) => (crate::missing::BUSY.to_owned(), true),
    }
}

pub fn dated(facts: &Tooltip) -> Option<String> {
    facts.hour.map(widget_data::date::format_date_time)
}

pub type LayFn = fn(&str, &Tooltip, (f32, f32), f32, Option<Part>, f32, &Tokens, &FamilyStyles, &dyn TextMeasure) -> Laid;
pub type HeightFn = fn(&Tooltip, f32, &Tokens, &FamilyStyles, &dyn TextMeasure) -> f32;

pub struct Painter {
    pub lay: LayFn,
    pub content_height: HeightFn,
}

static PAINTER: std::sync::OnceLock<Painter> = std::sync::OnceLock::new();

pub fn register(painter: Painter) {
    let _ = PAINTER.set(painter);
}

fn painter() -> &'static Painter {
    PAINTER.get().expect("detail facts painter was not registered; call app_details_ui::install()")
}

pub fn content_height(facts: &Tooltip, w: f32, tokens: &Tokens, styles: &FamilyStyles, text: &dyn TextMeasure) -> f32 {
    (painter().content_height)(facts, w, tokens, styles, text)
}

#[expect(clippy::too_many_arguments, reason = "one window's whole picture: its size, scroll, focus, facts and the shared style")]
pub fn lay(title: &str, facts: &Tooltip, size: (f32, f32), scroll: f32, focused: Option<Part>, ppp: f32, tokens: &Tokens, styles: &FamilyStyles, text: &dyn TextMeasure) -> Laid {
    (painter().lay)(title, facts, size, scroll, focused, ppp, tokens, styles, text)
}

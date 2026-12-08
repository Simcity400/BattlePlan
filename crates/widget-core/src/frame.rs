use std::hash::Hash;

use scene_marks::{Key, Node, Point, Rect, RectStyle, Role, ShapedText};

use crate::ctx::{Ctx, baseline};
use crate::icons::Icon;
use crate::out::Out;

pub use widget_data::frame::{BACK_TO, Drill, TOTAL, Total};

pub fn crumbs<T: Hash + Clone>(out: &mut Out<T>, drill: &Drill, frame_title: &str, rect: Rect, hover: Option<FrameControl>, cx: &Ctx<'_>) {
    crumbs_with(out, drill, frame_title, None, rect, hover, cx);
}

pub fn crumbs_with<T: Hash + Clone>(out: &mut Out<T>, drill: &Drill, frame_title: &str, share: Option<&str>, rect: Rect, hover: Option<FrameControl>, cx: &Ctx<'_>) {
    let f = &cx.styles.frame;
    let font = f.crumb_font;
    let sep = " \u{203a} ";
    let sep_w = cx.text.width(sep, &cx.ty(font));
    let tiny = rect.width() < cx.styles.breakdown.compressed_min;
    let last_name = drill.path.last().map(|n| match share {
        Some(s) => format!("{n} \u{b7} {s}"),
        None => n.clone(),
    });
    let names: Vec<&str> = std::iter::once(frame_title)
        .filter(|_| !tiny)
        .chain(drill.path.iter().take(drill.path.len().saturating_sub(1)).map(String::as_str))
        .chain(last_name.as_deref())
        .collect();
    let skipped = usize::from(tiny);
    let last = names.len().saturating_sub(1);
    let mut x = rect.x0;
    for (n, name) in names.iter().enumerate() {
        if n > 0 {
            let s = cx.shape(sep, font, None);
            out.b.text(Key::of(("frame", "crumb sep", n)), Point::new(x.round(), baseline(rect.y0, rect.height(), &s)), &s, cx.ink(f.crumb_quiet_ink));
            x += sep_w;
        }
        let t = cx.shape(name, font, Some((rect.x1 - x).max(0.0)));
        let w = t.width;
        let control = FrameControl::Crumb(u8::try_from(n + skipped).unwrap_or(u8::MAX));
        let ink = if n == last { f.crumb_quiet_ink } else if hover == Some(control) { f.title_ink } else { f.crumb_ink };
        out.b.text(Key::of(("frame", "crumb", n)), Point::new(x.round(), baseline(rect.y0, rect.height(), &t)), &t, cx.ink(ink));
        if n < last {
            let r = Rect::new(x, rect.y0, x + w, rect.y1);
            out.hit_frame(control, r);
            out.node(Node::new(Key::of(("hit", crate::out::Target::<T>::Frame(control))), Role::Button, r).name(format!("{} {name}", BACK_TO)));
        }
        x += w;
        if x >= rect.x1 {
            break;
        }
    }
}



pub fn total<T: Hash + Clone>(out: &mut Out<T>, total: &Total, rect: Rect, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.breakdown;
    let width = rect.width();
    let words = total.words(width < st.wide_min);
    let gap = st.dot_gap;
    let dot = total.lower().map_or(0.0, |_| st.dot_size + st.dot_gap);
    let shaped: Vec<(ShapedText, bool)> = words.iter().map(|(t, strong)| (cx.shape(t, if *strong { st.foot_figure_font } else { st.foot_font }, None), *strong)).collect();
    let w: f32 = shaped.iter().map(|(t, _)| t.width).sum::<f32>() + gap * shaped.len().saturating_sub(1) as f32;
    let start = (rect.x1 - dot - w).max(rect.x0);
    let mut x = start;
    for (n, (t, strong)) in shaped.into_iter().enumerate() {
        let ink = cx.ink(if strong { st.secondary_ink } else { st.tertiary_ink });
        let tw = t.width;
        out.b.text(Key::of(("frame", "total", n)), Point::new(x.round(), baseline(rect.y0, rect.height(), &t)), &t, ink);
        x += tw + gap;
    }
    let area = Rect::new(start, rect.y0, rect.x1, rect.y1);
    if total.lower().is_some() {
        let d = st.dot_size;
        let r = Rect::from_size((rect.x1 - d).round(), (rect.y0 + f32::midpoint(rect.height(), -d)).round(), d, d);
        out.b.rect(Key::of(("frame", "total", "dot")), r, &RectStyle::fill(cx.ink(st.warn_mark)).radius(d));
        out.hit_frame(FrameControl::Total, area);
    }
    let said = words.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join(" ");
    out.node(Node::new(Key::of(("frame", "total", "said")), Role::Label, area).name(TOTAL.to_owned()).value(said.clone(), said));
    start
}

pub fn shown_title(content: &FrameContent) -> String {
    content.back.as_ref().map_or_else(|| content.title.clone(), |d| d.title(&content.title))
}

pub use widget_data::frame::{CountryChip, DATE_RANGE, EXPAND, EXPAND_KEY, Expand, Exported, FOOT_PATH, FOOT_TOTAL, Form, FrameContent, FrameControl, HELD, LIVE, PINNED, READING, RESTORE, RESTORE_KEY, StaticTime, TimeChip, TimeMark as Mark, ViewSwitch, WHOLE_CAMPAIGN};

#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    Chip { text: Option<ShapedText>, flag: Option<Rect>, chevron: bool, mark: Option<Rect>, glyph: Option<(Rect, Icon)>, date: Option<crate::states::SlottedDate> },
    Menu,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub control: FrameControl,
    pub rect: Rect,
    pub hit: Rect,
    pub look: Look,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrameLayout {
    pub width: f32,
    pub height: f32,
    pub stage: u8,
    pub body: Rect,
    pub grip: Option<Rect>,
    pub icon: Option<Rect>,
    pub back: Option<Rect>,
    pub title: Option<(f32, ShapedText)>,
    pub measure: Option<Placed>,
    pub summary: Option<(f32, ShapedText)>,
    pub controls: Vec<Placed>,
    pub folded: Vec<FrameControl>,
}


#[derive(Clone, Copy)]
pub struct FrameImpl {
    pub layout: fn(&FrameContent, f32, f32, bool, &Ctx<'_>) -> FrameLayout,
    pub marks: fn(&FrameContent, &FrameLayout, Option<FrameControl>, bool, bool, &Ctx<'_>, &mut Out<()>),
}

static FRAME_IMPL: std::sync::OnceLock<FrameImpl> = std::sync::OnceLock::new();

pub fn register(frame: FrameImpl) {
    let _ = FRAME_IMPL.set(frame);
}

pub fn layout(content: &FrameContent, width: f32, height: f32, show_summary: bool, cx: &Ctx<'_>) -> FrameLayout {
    let f = FRAME_IMPL.get().expect("widget frame implementation was not registered; call widget_frame::install()");
    (f.layout)(content, width, height, show_summary, cx)
}

pub fn marks<T: Hash + Clone>(content: &FrameContent, l: &FrameLayout, hover: Option<FrameControl>, lit: bool, reduced: bool, cx: &Ctx<'_>, out: &mut Out<T>) {
    let f = FRAME_IMPL.get().expect("widget frame implementation was not registered; call widget_frame::install()");
    out.with_frame_out(|frame_out| (f.marks)(content, l, hover, lit, reduced, cx, frame_out));
}

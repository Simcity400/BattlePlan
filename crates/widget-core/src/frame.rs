use std::hash::Hash;

use scene_marks::{Key, Node, Point, Rect, RectStyle, Role, ShapedText};

use crate::ctx::{Ctx, baseline};
use crate::icons::Icon;
use crate::out::Out;

pub use widget_data::frame::{BACK_TO, Drill, Foot, NOT_RECORDED_KEY, Scope, TOTAL, Total, count_words, counted_scope, not_recorded, part_not_recorded, part_reasons, said_scope, shown_more};

pub const MORE_PATH: &str = "\u{2026}";
const SEPARATOR: &str = " \u{203a} ";
pub const COUNTRIES: (&str, &str) = ("Country", "Countries");

pub fn counted(rows: usize, top: Option<u32>, (one, many): (&str, &str)) -> String {
    match top.map(|t| t as usize).filter(|&t| t < rows) {
        Some(t) => format!("Top {} Of {} {many}", count_words(t), count_words(rows)),
        None if rows == 1 => format!("1 {one}"),
        None => format!("{} {many}", count_words(rows)),
    }
}

pub fn total_of_all(total: &Total, rows: usize, top: Option<u32>) -> Total {
    let unit = match top.map(|t| t as usize).filter(|&t| t < rows) {
        Some(_) => Some(std::sync::Arc::from(total.unit.as_deref().map_or_else(|| format!("In All {}", count_words(rows)), |unit| format!("{unit} In All {}", count_words(rows))))),
        None => total.unit.clone(),
    };
    Total { unit, ..total.clone() }
}

#[derive(Clone, Copy, Debug, Hash)]
pub struct FootContent<'a> {
    pub title: &'a str,
    pub path: Option<&'a Drill>,
    pub share: Option<&'a str>,
    pub scope: Option<&'a Scope>,
    pub total: Option<&'a Total>,
    pub part: Option<&'a str>,
    pub dash: Option<&'a str>,
}

impl FootContent<'_> {
    fn rows(&self) -> usize {
        let left = self.scope.is_some() || self.part.is_some() || self.dash.is_some();
        let last = self.path.is_some() || left || self.total.is_some();
        usize::from(last) + usize::from(self.path.is_some() && left)
    }

    pub fn left(&self) -> Option<Scope> {
        said_scope(self.scope, self.dash, self.part, self.total)
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct FootPlaced {
    pub band: Option<Rect>,
    pub total: Option<Rect>,
    pub scope: Option<Rect>,
    pub title_note: Option<String>,
    pub collapsed: Option<u8>,
}

pub fn dropped(content: &FrameContent, l: &FrameLayout) -> Option<Scope> {
    let says = |control: FrameControl| l.measure.iter().chain(&l.controls).find(|p| p.control == control).is_some_and(|p| matches!(&p.look, Look::Chip { text: Some(_), .. } | Look::Chip { date: Some(_), .. }));
    let measure = content.measure.as_deref().filter(|m| !m.is_empty() && !says(FrameControl::Measure)).map(str::to_owned);
    let when = match content.time.map(widget_data::frame::TimeChip::unwrapped) {
        Some(widget_data::frame::TimeChip::Campaign) if content.exported.is_some() => Some(WHOLE_CAMPAIGN.to_owned()),
        Some(widget_data::frame::TimeChip::Pinned { hour: Some(hour) }) => Some(format!("{} {}", widget_data::frame::PINNED, widget_data::date::format_day(hour))),
        Some(widget_data::frame::TimeChip::Range { span: Some((from, to)) }) => Some(format!("{} \u{2013} {}", widget_data::date::format_day(from), widget_data::date::format_day(to))),
        _ => None,
    }
    .filter(|_| !says(FrameControl::Time));
    let said: Vec<String> = content.campaign.iter().cloned().chain(measure).chain(when).collect();
    (!said.is_empty()).then(|| Scope { text: said.join(" \u{b7} "), note: None })
}

pub fn foot_height(content: &FootContent<'_>, cx: &Ctx<'_>) -> f32 {
    let f = &cx.styles.frame;
    match content.rows() {
        0 => 0.0,
        rows => f.foot_gap + f.foot_row_height * rows as f32,
    }
}

pub(crate) fn foot_on_title<T: Hash + Clone>(out: &mut Out<T>, content: &FootContent<'_>, layout: &FrameLayout, cx: &Ctx<'_>) -> FootPlaced {
    let Some((x, title)) = &layout.title else { return FootPlaced::default() };
    let scope = content.left();
    let total = content.total.map(Total::said);
    let words: Vec<_> = scope.as_ref().map(|s| s.text.as_str()).into_iter().chain(content.share).chain(total.as_deref()).collect();
    if words.is_empty() {
        return FootPlaced::default();
    }
    let f = &cx.styles.frame;
    let area = Rect::new(*x, 0.0, x + title.width, f.header_height);
    if content.part.is_some() || content.dash.is_some() || content.total.is_some_and(|t| t.reason().is_some()) {
        let left = layout.grip.or(layout.back).or(layout.icon).map_or(*x, |r| r.x0);
        let dot = warning_dot(out, Key::of(("frame", "scope", "dot")), f32::midpoint(left, -f.foot_dot_size).max(0.0), area, f, cx);
        out.hit_frame(FrameControl::Scope, dot);
    }
    if !title.truncated && layout.back.is_none() {
        out.hit_frame(FrameControl::Title, area);
    }
    let mut text = words.join(" \u{b7} ");
    let node = Node::new(Key::of(("frame", "scope", "said")), Role::Label, area).name(text.clone());
    let mut notes: Vec<_> = scope.as_ref().and_then(|s| s.note.as_deref()).into_iter().flat_map(str::lines).collect();
    if let Some(reason) = content.total.and_then(Total::reason)
        && !notes.contains(&reason)
    {
        notes.push(reason);
    }
    if notes.is_empty() {
        out.node(node);
    } else {
        let note = notes.join("\n");
        text.push('\n');
        text.push_str(&note);
        out.node(node.value(note.clone(), note));
    }
    FootPlaced { scope: Some(area), title_note: Some(text), ..FootPlaced::default() }
}

pub fn foot<T: Hash + Clone>(out: &mut Out<T>, content: &FootContent<'_>, body: Rect, hover: Option<FrameControl>, cx: &Ctx<'_>) -> (Rect, FootPlaced) {
    let f = &cx.styles.frame;
    let height = foot_height(content, cx).min(body.height());
    if height <= 0.0 {
        return (body, FootPlaced::default());
    }
    let band = Rect::new(body.x0, body.y1 - height, body.x1, body.y1);
    let rest = Rect::new(body.x0, body.y0, body.x1, band.y0);
    let row_h = f.foot_row_height.min(band.height());
    let last = Rect::new(band.x0, band.y1 - row_h, band.x1, band.y1);
    let mut placed = FootPlaced { band: Some(band), ..FootPlaced::default() };
    let left = match content.total {
        Some(t) => {
            let area = total(out, t, last, cx);
            placed.total = Some(area);
            area.x0 - f.foot_slot_gap
        }
        None => last.x1,
    };
    let left_slot = Rect::new(last.x0, last.y0, left.max(last.x0), last.y1);
    match (content.path, content.left()) {
        (Some(drill), scope) => {
            placed.collapsed = crumbs(out, drill, content.title, content.share, left_slot, hover, cx);
            if let Some(scope) = scope {
                let above = Rect::new(band.x0, (last.y0 - row_h).max(band.y0), band.x1, last.y0);
                placed.scope = scoped(out, &scope, above, cx);
            }
        }
        (None, Some(scope)) => placed.scope = scoped(out, &scope, left_slot, cx),
        (None, None) => {}
    }
    (rest, placed)
}

fn scoped<T: Hash + Clone>(out: &mut Out<T>, scope: &Scope, rect: Rect, cx: &Ctx<'_>) -> Option<Rect> {
    let f = &cx.styles.frame;
    let room = rect.width().max(0.0);
    let full = cx.fit_label(&scope.text, f.foot_font, room);
    let keyed = widget_data::frame::keyed(&scope.text);
    let truncated = full.truncated;
    let marked = (keyed.part && !keyed.own.is_empty()) || (truncated && (keyed.dash || keyed.part));
    let dot = marked && keyed.part && room >= f.foot_dot_size;
    let dot_w = if dot { f.foot_dot_size + f.foot_word_gap } else { 0.0 };
    let key = (marked && keyed.dash).then(|| cx.fit_label(NOT_RECORDED_KEY, f.foot_font, (room - dot_w).max(0.0))).filter(|k| !k.truncated && k.width > 0.0);
    let key_w = key.as_ref().map_or(0.0, |k| k.width);
    let t = if marked {
        let gap = if key.is_some() { f.foot_word_gap } else { 0.0 };
        cx.fit_label(keyed.own, f.foot_font, (room - dot_w - key_w - gap).max(0.0))
    } else {
        full
    };
    if t.width <= 0.0 && !dot && key.is_none() {
        return None;
    }
    let mut end = rect.x0 + t.width;
    if let Some(k) = key {
        let x = if t.width > 0.0 { end + f.foot_word_gap } else { rect.x0 };
        foot_word(Key::of(("frame", "scope", "key")), Point::new(x.round(), baseline(rect.y0, rect.height(), &k)), &k, cx, out);
        end = x + k.width;
    }
    if dot {
        let x = if end > rect.x0 { end + f.foot_word_gap } else { rect.x0 };
        warning_dot(out, Key::of(("frame", "scope", "dot")), x, rect, f, cx);
        end = x + f.foot_dot_size;
    }
    let area = Rect::new(rect.x0, rect.y0, end, rect.y1);
    out.b.text(Key::of(("frame", "scope")), Point::new(rect.x0.round(), baseline(rect.y0, rect.height(), &t)), &t, cx.ink(f.foot_ink));
    let node = Node::new(Key::of(("frame", "scope", "said")), Role::Label, area).name(scope.text.clone());
    if truncated || scope.note.is_some() {
        out.hit_frame(FrameControl::Scope, area);
    }
    out.node(match &scope.note {
        Some(note) => node.value(note.clone(), note.clone()),
        None => node,
    });
    Some(area)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Crumb {
    Name(usize),
    Collapsed(usize),
}

fn fitted(widths: &[f32], sep: f32, more: f32, room: f32) -> Vec<Crumb> {
    let n = widths.len();
    if n == 0 {
        return Vec::new();
    }
    let width = |root: bool, from: usize| {
        let root = root && from > 0;
        let names: f32 = widths[from..].iter().sum::<f32>() + if root { widths[0] } else { 0.0 };
        let gap = from > usize::from(root);
        let pieces = n - from + usize::from(root) + usize::from(gap);
        names + if gap { more } else { 0.0 } + sep * pieces.saturating_sub(1) as f32
    };
    let mut from = n - 1;
    let mut root = false;
    if from > 0 && width(false, from - 1) <= room {
        from -= 1;
    }
    if from > 0 && width(true, from) <= room {
        root = true;
    }
    while from > usize::from(root) && width(root, from - 1) <= room {
        from -= 1;
    }
    let root = root && from > 0;
    let mut out = Vec::with_capacity(n + 1);
    if root {
        out.push(Crumb::Name(0));
    }
    if from > usize::from(root) {
        out.push(Crumb::Collapsed(from - 1));
    }
    out.extend((from..n).map(Crumb::Name));
    out
}

fn crumbs<T: Hash + Clone>(out: &mut Out<T>, drill: &Drill, frame_title: &str, share: Option<&str>, rect: Rect, hover: Option<FrameControl>, cx: &Ctx<'_>) -> Option<u8> {
    let f = &cx.styles.frame;
    let font = f.foot_font;
    let style = cx.ty(font);
    let current = drill.path.last().map(|n| match share {
        Some(s) => format!("{n} \u{b7} {s}"),
        None => n.clone(),
    });
    let skipped = usize::from(frame_title.is_empty());
    let names: Vec<&str> = std::iter::once(frame_title).filter(|t| !t.is_empty()).chain(drill.path.iter().take(drill.path.len().saturating_sub(1)).map(String::as_str)).chain(current.as_deref()).collect();
    let widths: Vec<f32> = names.iter().map(|n| cx.text.width(n, &style)).collect();
    let sep_w = cx.text.width(SEPARATOR, &style);
    let more_w = cx.text.width(MORE_PATH, &style);
    let last = names.len().saturating_sub(1);
    let full = drill.path(frame_title);
    let mut collapsed = None;
    let mut x = rect.x0;
    for (n, crumb) in fitted(&widths, sep_w, more_w, rect.width()).into_iter().enumerate() {
        if n > 0 {
            let s = cx.shape(SEPARATOR, font, None);
            out.b.text(Key::of(("frame", "crumb sep", n)), Point::new(x.round(), baseline(rect.y0, rect.height(), &s)), &s, cx.ink(f.foot_ink));
            x += sep_w;
        }
        let (index, text) = match crumb {
            Crumb::Name(i) => (i, names[i]),
            Crumb::Collapsed(i) => (i, MORE_PATH),
        };
        let t = cx.fit_label(text, font, (rect.x1 - x).max(0.0));
        let control = FrameControl::Crumb(u8::try_from(index + skipped).unwrap_or(u8::MAX));
        let link = index < last;
        let ink = if !link { f.foot_ink } else if hover == Some(control) { f.title_ink } else { f.foot_link_ink };
        out.b.text(Key::of(("frame", "crumb", n)), Point::new(x.round(), baseline(rect.y0, rect.height(), &t)), &t, cx.ink(ink));
        let r = Rect::new(x, rect.y0, x + t.width, rect.y1);
        if link {
            out.hit_frame(control, r);
            let node = Node::new(Key::of(("hit", crate::out::Target::<T>::Frame(control))), Role::Button, r).name(format!("{BACK_TO} {}", names[index]));
            out.node(if matches!(crumb, Crumb::Collapsed(_)) { node.value(full.clone(), full.clone()) } else { node });
        } else {
            out.node(Node::new(Key::of(("frame", "crumb", "current")), Role::Label, r).name(names[index].to_owned()).value(full.clone(), full.clone()));
        }
        if let Crumb::Collapsed(i) = crumb {
            collapsed = u8::try_from(i + skipped).ok();
        }
        x = r.x1;
        if x >= rect.x1 {
            break;
        }
    }
    collapsed
}

fn total<T: Hash + Clone>(out: &mut Out<T>, total: &Total, rect: Rect, cx: &Ctx<'_>) -> Rect {
    let f = &cx.styles.frame;
    let words = total.words(rect.width() < f.foot_compact_width);
    let gap = f.foot_word_gap;
    let dot = total.lower().map_or(0.0, |_| f.foot_dot_size + gap);
    let kept = std::mem::take(&mut out.foot_words);
    let shaped: Vec<(ShapedText, bool)> = words
        .iter()
        .map(|(t, strong)| {
            let style = cx.ty(if *strong { f.foot_figure_font } else { f.foot_font });
            let text = kept.iter().find(|(was, at, _)| was == t && *at == style).map_or_else(|| cx.text.shape(t, &style, None), |(.., shaped)| shaped.clone());
            out.foot_words.push((t.to_string(), style, text.clone()));
            (text, *strong)
        })
        .collect();
    let w: f32 = shaped.iter().map(|(t, _)| t.width).sum::<f32>() + gap * shaped.len().saturating_sub(1) as f32;
    let start = (rect.x1 - dot - w).max(rect.x0);
    let mut x = start;
    for (n, (t, strong)) in shaped.into_iter().enumerate() {
        let tw = t.width;
        out.b.text(Key::of(("frame", "total", n)), Point::new(x.round(), baseline(rect.y0, rect.height(), &t)), &t, cx.ink(if strong { f.foot_figure_ink } else { f.foot_ink }));
        x += tw + gap;
    }
    let area = Rect::new(start, rect.y0, rect.x1, rect.y1);
    if total.lower().is_some() {
        warning_dot(out, Key::of(("frame", "total", "dot")), rect.x1 - f.foot_dot_size, rect, f, cx);
    }
    out.hit_frame(FrameControl::Total, area);
    let said = total.said();
    out.node(Node::new(Key::of(("frame", "total", "said")), Role::Label, area).name(TOTAL.to_owned()).value(said.clone(), said));
    area
}

fn warning_dot<T: Hash + Clone>(out: &mut Out<T>, key: Key, x: f32, row: Rect, f: &scene_style::FrameStyle, cx: &Ctx<'_>) -> Rect {
    let d = f.foot_dot_size;
    let r = Rect::from_size(x.round(), (row.y0 + f32::midpoint(row.height(), -d)).round(), d, d);
    out.b.rect(key, r, &RectStyle::fill(cx.ink(f.foot_dot_mark)).radius(d));
    r
}

pub fn total_tooltip(total: &Total, anchor: Rect) -> crate::tooltip::Tooltip {
    use crate::tooltip::{TipRow, TipValue, Tooltip};
    let value = match (total.value.measured(), total.reason()) {
        (None, Some(why)) => TipValue::NotRecorded(crate::value::Reason::from(why)),
        _ => TipValue::Figure(total.figure_words(false).into_iter().skip(1).map(|(t, _)| t).collect::<Vec<_>>().join(" ")),
    };
    Tooltip::new(TOTAL, None, vec![TipRow::new(TOTAL, value).strong()], anchor).note(total.reason().map(str::to_owned))
}

pub fn shown_title(content: &FrameContent) -> String {
    content.back.as_ref().map_or_else(|| content.title.clone(), |d| d.title(&content.title))
}

pub use widget_data::frame::{CountryChip, DATE_RANGE, EXPAND, Expand, Exported, FOOT_PATH, FOOT_TOTAL, Form, FrameContent, FrameControl, HELD, LIVE, PINNED, READING, RESTORE, StaticTime, TimeChip, TimeMark as Mark, ViewDrawn, ViewSwitch, WHOLE_CAMPAIGN};

#[derive(Clone, Debug, PartialEq)]
#[expect(clippy::large_enum_variant, reason = "nearly every control is a chip, so boxing it would add an allocation to each one and save nothing")]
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
    pub label: Option<String>,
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


impl FrameLayout {
    pub fn shifted(self, dx: f32) -> Self {
        let by = |r: Rect| Rect::new(r.x0 + dx, r.y0, r.x1 + dx, r.y1);
        let placed = |p: Placed| {
            let look = match p.look {
                Look::Chip { text, flag, chevron, mark, glyph, date } => Look::Chip { text, flag: flag.map(by), chevron, mark: mark.map(by), glyph: glyph.map(|(r, i)| (by(r), i)), date },
                Look::Menu => Look::Menu,
            };
            Placed { rect: by(p.rect), hit: by(p.hit), look, ..p }
        };
        FrameLayout {
            body: by(self.body),
            grip: self.grip.map(by),
            icon: self.icon.map(by),
            back: self.back.map(by),
            title: self.title.map(|(x, t)| (x + dx, t)),
            measure: self.measure.map(placed),
            summary: self.summary.map(|(x, t)| (x + dx, t)),
            controls: self.controls.into_iter().map(placed).collect(),
            ..self
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyStop {
    Panel,
    Control(FrameControl),
    Body(u8),
}

#[derive(Clone, Copy)]
pub struct FrameImpl {
    pub layout: fn(&FrameContent, f32, f32, bool, &Ctx<'_>) -> FrameLayout,
    pub marks: fn(&FrameContent, &FrameLayout, Option<FrameControl>, bool, bool, &Ctx<'_>, &mut Out<()>),
    pub ring: fn(&FrameLayout, KeyStop, Option<Rect>, &Ctx<'_>, &mut Out<()>),
    pub tag: fn(Key, Rect, &str, &Ctx<'_>, &mut Out<()>),
    pub foot_word: fn(Key, Point, &ShapedText, &Ctx<'_>, &mut Out<()>),
    pub rail: fn(Key, (Rect, Rect), &Ctx<'_>, &mut Out<()>),
}

static FRAME_IMPL: std::sync::OnceLock<FrameImpl> = std::sync::OnceLock::new();

pub fn register(frame: FrameImpl) {
    let _ = FRAME_IMPL.set(frame);
}

pub fn layout_in(content: &FrameContent, (width, height): (f32, f32), show_summary: bool, column: Option<f32>, cx: &Ctx<'_>) -> FrameLayout {
    match column.filter(|c| *c < width) {
        Some(c) => FrameLayout { width, ..layout(content, c, height, show_summary, cx).shifted(f32::midpoint(width - c, 0.0).round()) },
        None => layout(content, width, height, show_summary, cx),
    }
}

pub fn layout(content: &FrameContent, width: f32, height: f32, show_summary: bool, cx: &Ctx<'_>) -> FrameLayout {
    let f = FRAME_IMPL.get().expect("widget frame implementation was not registered; call widget_frame::install()");
    (f.layout)(content, width, height, show_summary, cx)
}

pub fn marks<T: Hash + Clone>(content: &FrameContent, l: &FrameLayout, hover: Option<FrameControl>, lit: bool, reduced: bool, cx: &Ctx<'_>, out: &mut Out<T>) {
    let f = FRAME_IMPL.get().expect("widget frame implementation was not registered; call widget_frame::install()");
    out.with_frame_out(|frame_out| (f.marks)(content, l, hover, lit, reduced, cx, frame_out));
}

pub fn tag<T: Hash + Clone>(key: Key, rect: Rect, tag: &str, cx: &Ctx<'_>, out: &mut Out<T>) {
    let f = FRAME_IMPL.get().expect("widget frame implementation was not registered; call widget_frame::install()");
    out.with_frame_out(|frame_out| (f.tag)(key, rect, tag, cx, frame_out));
}

pub fn foot_word<T: Hash + Clone>(key: Key, at: Point, text: &ShapedText, cx: &Ctx<'_>, out: &mut Out<T>) {
    let f = FRAME_IMPL.get().expect("widget frame implementation was not registered; call widget_frame::install()");
    out.with_frame_out(|frame_out| (f.foot_word)(key, at, text, cx, frame_out));
}

pub fn row_rail<T: Hash + Clone, Row>(key: Key, area: Rect, scroll: f32, rows: &impl crate::Rows<Row>, cx: &Ctx<'_>, out: &mut Out<T>) {
    let end = crate::list::track(rows).end();
    rail(key, crate::list::Rail::down(area, scroll, end, &cx.styles.frame), cx, out);
}

pub fn column_rail<T: Hash + Clone>(key: Key, area: Rect, scroll: f32, end: f32, cx: &Ctx<'_>, out: &mut Out<T>) {
    let frame = &cx.styles.frame;
    let gap = frame.rail_gap.min((frame.body_pad_bottom - frame.rail_width).max(0.0));
    let columns = area.translate(0.0, gap - frame.rail_gap);
    rail(key, crate::list::Rail::across(columns, scroll, end, frame), cx, out);
}

fn rail<T: Hash + Clone>(key: Key, rail: Option<crate::list::Rail>, cx: &Ctx<'_>, out: &mut Out<T>) {
    let Some(rail) = rail else { return };
    let f = FRAME_IMPL.get().expect("widget frame implementation was not registered; call widget_frame::install()");
    out.rails.push(rail);
    let style = &cx.styles.frame;
    let stamp = crate::paint::drawn_stamp((crate::paint::rect_bits(rail.track), crate::paint::rect_bits(rail.thumb), cx.ink(style.rail_track).0, cx.ink(style.rail_mark).0));
    out.still();
    out.b.set_clip(scene_marks::ClipId::WIDGET);
    out.group(key, stamp, |out| out.with_frame_out(|frame_out| (f.rail)(key, (rail.track, rail.thumb), cx, frame_out)));
}

pub fn ring<T: Hash + Clone>(l: &FrameLayout, stop: KeyStop, at: Option<Rect>, cx: &Ctx<'_>, out: &mut Out<T>) {
    let f = FRAME_IMPL.get().expect("widget frame implementation was not registered; call widget_frame::install()");
    out.with_frame_out(|frame_out| (f.ring)(l, stop, at, cx, frame_out));
}

#[cfg(test)]
mod tests {
    use super::{Crumb, fitted};

    #[test]
    fn a_setting_or_a_pinned_date_the_header_has_folded_is_said_in_the_foot() {
        use super::{FrameContent, FrameControl, FrameLayout, Look, Placed, Scope, dropped};
        use widget_data::frame::TimeChip;
        let hour = widget_data::date::engine_hour(widget_data::date::GameDate { year: 1941, month: 1, day: 1, hour: 1 }).unwrap();
        let content = FrameContent { title: "Military Factory Spending".into(), measure: Some("Air".into()), time: Some(TimeChip::Pinned { hour: Some(hour) }), ..FrameContent::default() };
        let rect = scene_marks::Rect::new(0.0, 0.0, 10.0, 10.0);
        let chip = |control, text: bool| Placed { control, rect, hit: rect, look: Look::Chip { text: text.then(|| scene_marks::ShapedText::default()), flag: None, chevron: true, mark: None, glyph: None, date: None }, name: String::new(), label: None };
        let laid = |measure: bool, time: bool| FrameLayout { width: 300.0, height: 200.0, stage: 0, body: rect, grip: None, icon: None, back: None, title: None, measure: Some(chip(FrameControl::Measure, measure)), summary: None, controls: vec![chip(FrameControl::Time, time)], folded: Vec::new() };
        assert_eq!(dropped(&content, &laid(true, true)), None, "a header that shows both says them itself");
        assert_eq!(dropped(&content, &laid(false, true)), Some(Scope { text: "Air".into(), note: None }), "a measure folded to its icon is said in the foot");
        assert_eq!(dropped(&content, &laid(false, false)), Some(Scope { text: "Air \u{b7} Pinned 1 Jan 1941".into(), note: None }), "and so is a pinned date folded to its icon");
        let live = FrameContent { time: Some(TimeChip::Live { playing: false }), measure: None, ..content };
        assert_eq!(dropped(&live, &laid(false, false)), None, "a live widget follows the playhead, so its folded chip says nothing new");
        let elsewhere = FrameContent { campaign: Some("Second Campaign".into()), ..live };
        assert_eq!(dropped(&elsewhere, &laid(true, true)), Some(Scope { text: "Second Campaign".into(), note: None }), "a widget reading a campaign the top bar does not name says which, at every width");
        let pinned = FrameContent { time: Some(TimeChip::Pinned { hour: Some(hour) }), ..elsewhere };
        assert_eq!(dropped(&pinned, &laid(true, false)), Some(Scope { text: "Second Campaign \u{b7} Pinned 1 Jan 1941".into(), note: None }), "the campaign leads what the foot says the header does not");
    }

    #[test]
    fn a_narrow_path_keeps_the_current_level_and_collapses_the_middle_ancestors_into_one_control() {
        let widths = [60.0, 50.0, 50.0, 50.0, 70.0];
        assert_eq!(fitted(&widths, 10.0, 8.0, 1000.0), (0..5).map(Crumb::Name).collect::<Vec<_>>(), "a path with room shows every level");
        assert_eq!(fitted(&widths, 10.0, 8.0, 230.0), [Crumb::Name(0), Crumb::Collapsed(2), Crumb::Name(3), Crumb::Name(4)], "the root, the parent and the current level stay; the rest collapse");
        assert_eq!(fitted(&widths, 10.0, 8.0, 150.0), [Crumb::Collapsed(2), Crumb::Name(3), Crumb::Name(4)], "with less room the root collapses too");
        assert_eq!(fitted(&widths, 10.0, 8.0, 40.0), [Crumb::Collapsed(3), Crumb::Name(4)], "the current level is never dropped");
        assert_eq!(fitted(&[60.0, 70.0], 10.0, 8.0, 100.0), [Crumb::Collapsed(0), Crumb::Name(1)]);
        assert_eq!(fitted(&[70.0], 10.0, 8.0, 10.0), [Crumb::Name(0)]);
    }
}

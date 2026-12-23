use std::hash::Hash;

use scene_marks::{Key, Node, Point, Rect, Role, ShapedText};

use crate::ctx::{Ctx, baseline};
use crate::icons::Icon;
use crate::out::Out;

pub use widget_data::frame::{BACK_TO, COUNTRIES, Count, Cut, Drill, Foot, Lead, Phrase, ROWS, Scope, TOTAL, Total, count_words, counted_scope, shown_more};

pub(crate) const MORE_PATH: &str = "\u{2026}";
const SEPARATOR: &str = " \u{203a} ";

#[derive(Clone, Debug, PartialEq)]
struct Fold {
    scope: Option<Vec<Phrase>>,
    total: Option<Total>,
    short: bool,
}

fn folded(phrase: &Phrase) -> Vec<Phrase> {
    match phrase {
        Phrase::Count(count) => count.folds().into_iter().map(Phrase::Count).collect(),
        other => vec![other.clone()],
    }
}

fn folds(scope: Option<&Scope>, total: Option<&Total>, all: Option<usize>) -> Vec<Fold> {
    let own: Vec<Phrase> = scope.map(|s| s.phrases.clone()).unwrap_or_default();
    let keyed = |own: &[Phrase]| own.to_vec();
    let at = own.iter().position(|p| folded(p).len() > 1);
    let counts: Vec<Option<Vec<Phrase>>> = match (scope, at) {
        (None, _) => vec![None],
        (Some(_), None) => vec![Some(keyed(&own))],
        (Some(_), Some(at)) => folded(&own[at]).into_iter().map(|c| Some(keyed(&[&own[..at], &[c], &own[at + 1..]].concat()))).collect(),
    };
    let shortest: Vec<Phrase> = match at {
        Some(at) => [&own[..at], &[folded(&own[at]).pop().unwrap_or_else(|| own[at].clone())], &own[at + 1..]].concat(),
        None => own,
    };
    let others: Vec<usize> = (0..shortest.len()).filter(|&i| Some(i) != at).collect();
    let trailing = (0..others.len()).rev().map(|kept| {
        let dropped = &others[kept..];
        Some(keyed(&shortest.iter().enumerate().filter(|(i, _)| !dropped.contains(i)).map(|(_, p)| p.clone()).collect::<Vec<_>>()))
    });
    let (whole, cut) = (total.map(|t| t.of_all(all)), total.cloned());
    let mut out = vec![Fold { scope: counts[0].clone(), total: whole, short: false }];
    out.extend(counts.iter().map(|scope| Fold { scope: scope.clone(), total: cut.clone(), short: false }));
    out.push(Fold { scope: counts.last().cloned().flatten(), total: cut.clone(), short: true });
    out.extend(trailing.filter(|scope| scope.as_deref().is_some_and(|s| !widget_data::frame::said(s).is_empty())).map(|scope| Fold { scope, total: cut.clone(), short: true }));
    out.dedup();
    out
}

#[derive(Clone, Copy, Debug, Hash)]
pub struct FootContent<'a> {
    pub title: &'a str,
    pub path: Option<&'a Drill>,
    pub share: Option<&'a str>,
    pub scope: Option<&'a Scope>,
    pub total: Option<&'a Total>,
    pub all: Option<usize>,
}

impl FootContent<'_> {
    fn rows(&self) -> usize {
        let left = self.scope.is_some();
        let last = self.path.is_some() || left || self.total.is_some();
        usize::from(last) + usize::from(self.path.is_some() && left)
    }

    pub fn left(&self) -> Option<Scope> {
        self.scope.cloned()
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
    let named_flag = content.measure_flag.is_some() && l.measure.is_some();
    let measure = content.measure.as_deref().filter(|m| !m.is_empty() && *m != "All" && !named_flag && !says(FrameControl::Measure)).map(str::to_owned);
    let when = match content.time.map(widget_data::frame::TimeChip::unwrapped) {
        Some(widget_data::frame::TimeChip::Campaign) if content.exported.is_some() => Some(WHOLE_CAMPAIGN.to_owned()),
        Some(widget_data::frame::TimeChip::Pinned { hour: Some(hour) }) => Some(format!("{} {}", widget_data::frame::PINNED, widget_data::date::format_day(hour))),
        Some(widget_data::frame::TimeChip::Range { span: Some((from, to)) }) => Some(format!("{} \u{2013} {}", widget_data::date::format_day(from), widget_data::date::format_day(to))),
        _ => None,
    }
    .filter(|_| !says(FrameControl::Time));
    let follows = |c: &CountryChip| c.art.as_ref().is_some_and(crate::Art::is_flag) && !c.pinned;
    let country = content.country.as_ref().filter(|c| c.count.is_none() && c.shown.is_none() && !follows(c) && c.art.as_ref().is_none_or(|a| Icon::from_handle(&a.handle).is_none())).filter(|_| content.exported.is_none() && !content.pane && l.controls.iter().all(|p| p.control != FrameControl::Country)).map(|c| c.label.clone());
    let said: Vec<String> = content.campaign.iter().cloned().chain(country).chain(measure).chain(when).collect();
    (!said.is_empty()).then(|| Scope::of(said.into_iter().map(Phrase::said)))
}

pub(crate) fn shown_measure<'a>(content: &'a FrameContent, l: &FrameLayout) -> Option<&'a str> {
    let Look::Chip { text: Some(text), .. } = &l.measure.as_ref()?.look else { return None };
    content.measure.as_deref().filter(|_| !text.truncated)
}

pub(crate) fn header_words(content: &FrameContent, l: &FrameLayout, body_heading: Option<&str>) -> Vec<String> {
    let measure = shown_measure(content, l).map(str::to_owned);
    std::iter::once(content.title.clone()).chain(body_heading.map(str::to_owned)).chain(measure).chain(l.controls.iter().filter_map(|p| p.label.clone())).filter(|w| !w.is_empty()).collect()
}

pub(crate) fn said_once(scope: Option<Scope>, header: &[String], unit: Option<&str>) -> Option<Scope> {
    let scope = scope?;
    let said = |words: &str| {
        header.iter().any(|said| said.eq_ignore_ascii_case(words) || said.rsplit_once(": ").is_some_and(|(_, last)| last.eq_ignore_ascii_case(words)))
            || header.first().and_then(|title| title.strip_prefix(words)).is_some_and(|rest| rest.starts_with(' '))
            || unit.is_some_and(|unit| unit.eq_ignore_ascii_case(words) || unit.strip_suffix(words).is_some_and(|prefix| prefix.ends_with(' ')))
    };
    let phrases: Vec<Phrase> = scope
        .phrases
        .iter()
        .filter(|phrase| !said(&phrase.words()))
        .map(|phrase| match phrase {
            Phrase::Ranked { lead: Some(lead), by: Some(by) } if said(by) => Phrase::Ranked { lead: Some(*lead), by: None },
            other => other.clone(),
        })
        .collect();
    (!phrases.is_empty()).then(|| Scope { phrases, ..scope })
}

pub(crate) fn foot_height(content: &FootContent<'_>, cx: &Ctx<'_>) -> f32 {
    let f = &cx.styles.frame;
    match content.rows() {
        0 => 0.0,
        rows => f.foot_gap + f.foot_row_height * rows as f32,
    }
}

pub(crate) fn foot_on_title<T: Hash + Clone>(out: &mut Out<T>, content: &FootContent<'_>, layout: &FrameLayout, cx: &Ctx<'_>) -> FootPlaced {
    let Some((x, title)) = &layout.title else { return FootPlaced::default() };
    let scope = content.left();
    let total = content.total.map(|t| t.of_all(content.all).printed());
    let said = scope.as_ref().map(Scope::text);
    let words: Vec<_> = said.as_deref().into_iter().chain(content.share).chain(total.as_deref()).collect();
    if words.is_empty() {
        return FootPlaced::default();
    }
    let f = &cx.styles.frame;
    let area = Rect::new(*x, 0.0, x + title.width, f.header_height);
    if !title.truncated && layout.back.is_none() {
        out.hit_frame(FrameControl::Title, area);
    }
    let text = words.join(" \u{b7} ");
    let spoken_total = content.total.map(|t| t.of_all(content.all).said());
    let spoken: Vec<_> = said.as_deref().into_iter().chain(content.share).chain(spoken_total.as_deref()).collect();
    out.node(Node::new(Key::of(("frame", "scope", "said")), Role::Label, area).name(spoken.join(" \u{b7} ")));
    FootPlaced { scope: Some(area), title_note: Some(text), ..FootPlaced::default() }
}

pub fn foot<T: Hash + Clone>(out: &mut Out<T>, content: &FootContent<'_>, body: Rect, body_total: Option<Rect>, hover: Option<FrameControl>, cx: &Ctx<'_>) -> (Rect, FootPlaced) {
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
    let scope = content.left();
    let beside = scope.as_ref().filter(|_| content.path.is_none());
    let crumb = content.path.and_then(|d| d.path.last()).map_or(0.0, |name| cx.text.width(name, &cx.ty(f.foot_font)) + f.foot_slot_gap);
    let total_in_foot = match (body_total, content.total) {
        (Some(area), Some(value)) => {
            say_total(out, value, area);
            None
        }
        _ => content.total,
    };
    let steps = folds(beside, total_in_foot, content.all);
    let kept = std::mem::take(&mut out.foot_words);
    let measured: std::cell::RefCell<Vec<FootWord>> = std::cell::RefCell::new(Vec::new());
    let word = |text: &str, style: scene_style::TypeStyle| -> ShapedText {
        if let Some((.., shaped)) = measured.borrow().iter().find(|(was, at, _)| was == text && *at == style) {
            return shaped.clone();
        }
        let shaped = kept.iter().find(|(was, at, _)| was == text && *at == style).map_or_else(|| cx.text.shape(text, &style, None), |(.., shaped)| shaped.clone());
        measured.borrow_mut().push((text.to_owned(), style, shaped.clone()));
        shaped
    };
    let fits = |fold: &Fold| fold.scope.as_deref().map_or(crumb, |s| scope_width(s, cx) + f.foot_slot_gap) + fold.total.as_ref().map_or(0.0, |t| total_width(t, fold.short, &word, cx)) <= last.width();
    let fit = steps.iter().find(|fold| fits(fold));
    let chosen = fit.unwrap_or_else(|| steps.last().expect("a foot always has a fold"));
    let left = match &chosen.total {
        Some(t) => {
            let area = total(out, t, chosen.short, last, &word, cx);
            if fit.is_none() || chosen.total != steps[0].total || (chosen.short && t.words(true) != t.words(false)) {
                out.hit_frame(FrameControl::Total, area);
            }
            placed.total = Some(area);
            area.x0 - f.foot_slot_gap
        }
        None => last.x1,
    };
    let left_slot = Rect::new(last.x0, last.y0, left.max(last.x0), last.y1);
    match (content.path, scope) {
        (Some(drill), scope) => {
            placed.collapsed = crumbs(out, drill, content.title, content.share, left_slot, hover, cx);
            if let Some(scope) = scope {
                let above = Rect::new(band.x0, (last.y0 - row_h).max(band.y0), band.x1, last.y0);
                let alone = folds(Some(&scope), None, None);
                let shown = alone.iter().filter_map(|fold| fold.scope.as_deref()).find(|s| scope_width(s, cx) <= above.width()).or_else(|| alone.last().and_then(|fold| fold.scope.as_deref())).unwrap_or(&scope.phrases);
                placed.scope = scoped(out, shown, &scope, above, cx);
            }
        }
        (None, Some(scope)) => placed.scope = scoped(out, chosen.scope.as_deref().unwrap_or(&scope.phrases), &scope, left_slot, cx),
        (None, None) => {}
    }
    (rest, placed)
}

fn scope_width(shown: &[Phrase], cx: &Ctx<'_>) -> f32 {
    let f = &cx.styles.frame;
    cx.text.width(&widget_data::frame::said(shown), &cx.ty(f.foot_font))
}

fn scoped<T: Hash + Clone>(out: &mut Out<T>, shown: &[Phrase], scope: &Scope, rect: Rect, cx: &Ctx<'_>) -> Option<Rect> {
    let f = &cx.styles.frame;
    let t = cx.fit_whole(&widget_data::frame::said(shown), f.foot_font, rect.width().max(0.0));
    if t.width <= 0.0 {
        return None;
    }
    out.b.text(Key::of(("frame", "scope")), Point::new(rect.x0.round(), baseline(rect.y0, rect.height(), &t)), &t, cx.ink(f.foot_ink));
    let area = Rect::new(rect.x0, rect.y0, rect.x0 + t.width, rect.y1);
    if t.truncated || shown != scope.phrases.as_slice() {
        out.hit_frame(FrameControl::Scope, area);
    }
    out.node(Node::new(Key::of(("frame", "scope", "said")), Role::Label, area).name(scope.text()));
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

type FootWord = (String, scene_style::TypeStyle, ShapedText);

fn total_width(total: &Total, short: bool, word: &impl Fn(&str, scene_style::TypeStyle) -> ShapedText, cx: &Ctx<'_>) -> f32 {
    let f = &cx.styles.frame;
    let words = total.words(short);
    words.iter().map(|(t, strong)| word(t, cx.ty(if *strong { f.foot_figure_font } else { f.foot_font })).width).sum::<f32>() + f.foot_word_gap * words.len().saturating_sub(1) as f32
}

fn total<T: Hash + Clone>(out: &mut Out<T>, total: &Total, short: bool, rect: Rect, word: &impl Fn(&str, scene_style::TypeStyle) -> ShapedText, cx: &Ctx<'_>) -> Rect {
    let f = &cx.styles.frame;
    let words = total.words(short);
    let gap = f.foot_word_gap;
    let shaped: Vec<(ShapedText, bool)> = words
        .iter()
        .map(|(t, strong)| {
            let style = cx.ty(if *strong { f.foot_figure_font } else { f.foot_font });
            let text = word(t, style);
            out.foot_words.push((t.to_string(), style, text.clone()));
            (text, *strong)
        })
        .collect();
    let w: f32 = shaped.iter().map(|(t, _)| t.width).sum::<f32>() + gap * shaped.len().saturating_sub(1) as f32;
    let start = (rect.x1 - w).max(rect.x0);
    let mut x = start;
    for (n, (t, strong)) in shaped.into_iter().enumerate() {
        let tw = t.width;
        out.b.text(Key::of(("frame", "total", n)), Point::new(x.round(), baseline(rect.y0, rect.height(), &t)), &t, cx.ink(if strong { f.foot_figure_ink } else { f.foot_ink }));
        x += tw + gap;
    }
    let area = Rect::new(start, rect.y0, rect.x1, rect.y1);
    say_total(out, total, area);
    area
}

fn say_total<T: Hash + Clone>(out: &mut Out<T>, total: &Total, area: Rect) {
    out.node(Node::new(Key::of(("frame", "total", "said")), Role::Label, area).name(TOTAL.to_owned()).value(total.printed(), total.said()));
}

pub(crate) fn total_tooltip(total: &Total, anchor: Rect) -> crate::tooltip::Tooltip {
    use crate::tooltip::{TipRow, TipValue, Tooltip};
    let value = TipValue::Figure(total.figure_words(false).into_iter().skip(1).map(|(t, _)| t).collect::<Vec<_>>().join(" "));
    Tooltip::new(String::new(), None, vec![TipRow::new(TOTAL, value).strong()], anchor)
}

pub fn shown_title(content: &FrameContent) -> String {
    content.back.as_ref().map_or_else(|| content.title.clone(), |d| d.title(&content.title))
}

pub use widget_data::frame::{Changing, CountryChip, DATE_RANGE, EXPAND, Expand, Exported, FOOT_PATH, FOOT_TOTAL, Form, FrameContent, FrameControl, HELD, LIVE, PINNED, READING, RESTORE, StaticTime, TimeChip, TimeMark as Mark, ViewDrawn, ViewSwitch, WHOLE_CAMPAIGN};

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
    pub back_disc: Option<Rect>,
    pub title: Option<(f32, ShapedText)>,
    pub measure: Option<Placed>,
    pub summary: Option<(f32, ShapedText)>,
    pub controls: Vec<Placed>,
    pub folded: Vec<FrameControl>,
}


impl FrameLayout {
    pub fn back_rect(&self) -> Option<Rect> {
        self.back_disc.or(self.back)
    }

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
            back_disc: self.back_disc.map(by),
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

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lights {
    pub hover: Option<FrameControl>,
    pub pressed: bool,
    pub lit: bool,
}

#[derive(Clone, Copy)]
pub struct FrameImpl {
    pub layout: fn(&FrameContent, f32, f32, bool, &Ctx<'_>) -> FrameLayout,
    pub marks: fn(&FrameContent, &FrameLayout, Option<FrameControl>, bool, bool, &Ctx<'_>, &mut Out<()>),
    pub lights: fn(&FrameContent, &FrameLayout, Lights, &Ctx<'_>, &mut Out<()>),
    pub ring: fn(&FrameLayout, KeyStop, Option<Rect>, &Ctx<'_>, &mut Out<()>),
    pub tag: fn(Key, Rect, &str, &Ctx<'_>, &mut Out<()>),
    pub foot_word: fn(Key, Point, &ShapedText, &Ctx<'_>, &mut Out<()>),
    pub rail: fn(Key, (Rect, Rect), &Ctx<'_>, &mut Out<()>),
}

static FRAME_IMPL: std::sync::OnceLock<FrameImpl> = std::sync::OnceLock::new();

pub fn register(frame: FrameImpl) {
    let _ = FRAME_IMPL.set(frame);
}

pub(crate) fn layout_in(content: &FrameContent, (width, height): (f32, f32), show_summary: bool, column: Option<f32>, cx: &Ctx<'_>) -> FrameLayout {
    match column.filter(|c| *c < width) {
        Some(c) => FrameLayout { width, ..layout(content, c, height, show_summary, cx).shifted(f32::midpoint(width - c, 0.0).round()) },
        None => layout(content, width, height, show_summary, cx),
    }
}

pub(crate) fn layout_spanning(content: &FrameContent, (width, height): (f32, f32), show_summary: bool, column: Option<f32>, cx: &Ctx<'_>) -> FrameLayout {
    match column.filter(|c| *c < width) {
        Some(c) => {
            let shift = if cx.tokens.appearance.centred { f32::midpoint(width - c, 0.0).round() } else { 0.0 };
            FrameLayout { body: layout(content, c, height, show_summary, cx).shifted(shift).body, ..layout(content, width, height, show_summary, cx) }
        }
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

pub fn lights<T: Hash + Clone>(content: &FrameContent, l: &FrameLayout, lights: Lights, cx: &Ctx<'_>, out: &mut Out<T>) {
    let f = FRAME_IMPL.get().expect("widget frame implementation was not registered; call widget_frame::install()");
    out.with_frame_out(|frame_out| (f.lights)(content, l, lights, cx, frame_out));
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
    let area = match out.rail_edge {
        Some((column, plate)) if (area.x1 - column).abs() <= cx.styles.frame.fit_slack => area.with_x(area.x0, plate),
        _ => area,
    };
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

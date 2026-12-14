use std::hash::Hash;

use scene_marks::{Key, Node, Point, Rect, Role, ShapedText};

use crate::ctx::{Ctx, baseline};
use crate::icons::Icon;
use crate::out::Out;

pub use widget_data::frame::{BACK_TO, Drill, Foot, NOT_RECORDED_KEY, Scope, TOTAL, Total, count_words, counted_scope, not_recorded, part_not_recorded, part_reasons, said_scope, shown_more};

pub const MORE_PATH: &str = "\u{2026}";
const SEPARATOR: &str = " \u{203a} ";
const SAID: &str = " \u{b7} ";
pub const COUNTRIES: (&str, &str) = ("Country", "Countries");

pub fn counted(rows: usize, top: Option<u32>, nouns: (&str, &str)) -> String {
    counted_by(rows, top, nouns, false)
}

pub fn counted_by(rows: usize, top: Option<u32>, (one, many): (&str, &str), lowest: bool) -> String {
    match top.map(|t| t as usize).filter(|&t| t < rows) {
        Some(t) => format!("{} {} Of {} {many}", if lowest { LOWEST } else { TOP }, count_words(t), count_words(rows)),
        None if rows == 1 => format!("1 {one}"),
        None => format!("{} {many}", count_words(rows)),
    }
}

const TOP: &str = "Top";
const LOWEST: &str = "Lowest";
const OF: &str = "Of";
const IN_ALL: &str = "In All";

pub fn total_of_all(total: &Total, rows: usize, top: Option<u32>) -> Total {
    let unit = match top.map(|t| t as usize).filter(|&t| t < rows) {
        Some(_) => Some(std::sync::Arc::from(total.unit.as_deref().map_or_else(|| format!("{IN_ALL} {}", count_words(rows)), |unit| format!("{unit} {IN_ALL} {}", count_words(rows))))),
        None => total.unit.clone(),
    };
    Total { unit, ..total.clone() }
}

fn is_count(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_digit() || c == ',')
}

fn untailed(total: &Total) -> Total {
    let Some(unit) = total.unit.as_deref() else { return total.clone() };
    let kept = match unit.strip_prefix(IN_ALL).and_then(|rest| rest.strip_prefix(' ')) {
        Some(n) if is_count(n) => None,
        _ => match unit.rsplit_once(&format!(" {IN_ALL} ")) {
            Some((base, n)) if is_count(n) => Some(std::sync::Arc::from(base)),
            _ => return total.clone(),
        },
    };
    Total { unit: kept, ..total.clone() }
}

fn count_folds(phrase: &str) -> Vec<String> {
    let parsed = [TOP, LOWEST].into_iter().find_map(|lead| phrase.strip_prefix(lead).and_then(|rest| rest.strip_prefix(' ')).map(|rest| (lead, rest))).and_then(|(lead, rest)| {
        let (top, rest) = rest.split_once(&format!(" {OF} "))?;
        let (n, _) = rest.split_once(' ')?;
        (is_count(top) && is_count(n)).then_some((lead, top, n))
    });
    match parsed {
        Some((lead, top, n)) => vec![phrase.to_owned(), format!("{lead} {top} {OF} {n}"), format!("{lead} {top}")],
        None => vec![phrase.to_owned()],
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Fold {
    scope: Option<String>,
    total: Option<Total>,
    short: bool,
}

fn folds(scope: Option<&str>, total: Option<&Total>) -> Vec<Fold> {
    let keyed = scope.map(widget_data::frame::keyed);
    let rekeyed = |phrases: &[String]| {
        let k = keyed.expect("a fold of a scope");
        let keys = [(k.dash, NOT_RECORDED_KEY), (k.part, widget_data::frame::PART_NOT_RECORDED)].into_iter().filter_map(|(on, key)| on.then_some(key));
        phrases.iter().map(String::as_str).filter(|p| !p.is_empty()).chain(keys).collect::<Vec<_>>().join(SAID)
    };
    let phrases: Vec<String> = keyed.map(|k| k.own.split(SAID).filter(|p| !p.is_empty()).map(str::to_owned).collect()).unwrap_or_default();
    let at = phrases.iter().position(|p| count_folds(p).len() > 1);
    let counts: Vec<Option<String>> = match (keyed, at) {
        (None, _) => vec![None],
        (Some(_), None) => vec![Some(rekeyed(&phrases))],
        (Some(_), Some(at)) => count_folds(&phrases[at]).into_iter().map(|c| Some(rekeyed(&[&phrases[..at], &[c], &phrases[at + 1..]].concat()))).collect(),
    };
    let shortest: Vec<String> = match at {
        Some(at) => [&phrases[..at], &[count_folds(&phrases[at]).pop().unwrap_or_default()], &phrases[at + 1..]].concat(),
        None => phrases,
    };
    let others: Vec<usize> = (0..shortest.len()).filter(|&i| Some(i) != at).collect();
    let trailing = (0..others.len()).rev().map(|kept| {
        let dropped = &others[kept..];
        Some(rekeyed(&shortest.iter().enumerate().filter(|(i, _)| !dropped.contains(i)).map(|(_, p)| p.clone()).collect::<Vec<_>>()))
    });
    let (whole, cut) = (total.cloned(), total.map(untailed));
    let mut out = vec![Fold { scope: counts[0].clone(), total: whole, short: false }];
    out.extend(counts.iter().map(|scope| Fold { scope: scope.clone(), total: cut.clone(), short: false }));
    out.push(Fold { scope: counts.last().cloned().flatten(), total: cut.clone(), short: true });
    out.extend(trailing.filter(|scope| scope.as_deref().is_some_and(|s| !s.is_empty())).map(|scope| Fold { scope, total: cut.clone(), short: true }));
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
    let follows = |c: &CountryChip| c.art.as_ref().is_some_and(crate::Art::is_flag) && !c.label.contains(SAID);
    let country = content.country.as_ref().filter(|c| c.count.is_none() && c.shown.is_none() && !follows(c) && c.art.as_ref().is_none_or(|a| Icon::from_handle(&a.handle).is_none())).filter(|_| content.exported.is_none() && !content.pane && l.controls.iter().all(|p| p.control != FrameControl::Country)).map(|c| c.label.clone());
    let said: Vec<String> = content.campaign.iter().cloned().chain(country).chain(measure).chain(when).collect();
    (!said.is_empty()).then(|| Scope { text: said.join(" \u{b7} "), note: None })
}

pub fn header_words(content: &FrameContent, l: &FrameLayout) -> Vec<String> {
    let measure = content.measure.clone().filter(|_| l.measure.as_ref().is_some_and(|p| matches!(&p.look, Look::Chip { text: Some(_), .. })));
    std::iter::once(content.title.clone()).chain(measure).chain(l.controls.iter().filter_map(|p| p.label.clone())).filter(|w| !w.is_empty()).collect()
}

pub fn said_once(scope: Option<Scope>, header: &[String]) -> Option<Scope> {
    let scope = scope?;
    let said = |words: &str| header.iter().any(|said| said.eq_ignore_ascii_case(words));
    let kept: Vec<&str> = scope
        .text
        .split(SAID)
        .filter(|phrase| !said(phrase))
        .map(|phrase| match phrase.rsplit_once(" By ") {
            Some((lead, by)) if said(by) => lead,
            _ => phrase,
        })
        .collect();
    if kept.is_empty() {
        return None;
    }
    Some(Scope { text: kept.join(SAID), ..scope })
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
        let dot = partial_mark(out, Key::of(("frame", "scope", "dot")), f32::midpoint(left, -f.foot_dot_size).max(0.0), area, f, cx);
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
    let scope = content.left();
    let total_part = content.total.is_some_and(|t| t.lower().is_some());
    let beside = scope.as_ref().filter(|_| content.path.is_none()).map(|s| s.text.as_str());
    let crumb = content.path.and_then(|d| d.path.last()).map_or(0.0, |name| cx.text.width(name, &cx.ty(f.foot_font)) + f.foot_slot_gap);
    let steps = folds(beside, content.total);
    let worded = total_part || scope.as_ref().is_some_and(|s| widget_data::frame::keyed(&s.text).part);
    let words = if worded && content.path.is_none() { cx.text.width(widget_data::frame::PART_NOT_RECORDED, &cx.ty(f.foot_font)) + f.foot_word_gap } else { 0.0 };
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
    let fits = |fold: &Fold, extra: f32| fold.scope.as_deref().map_or(crumb, |s| scope_width(s, cx) + f.foot_slot_gap) + fold.total.as_ref().map_or(0.0, |t| total_width(t, fold.short, &word, cx)) + extra <= last.width();
    let chosen = steps.iter().find(|fold| fits(fold, words)).or_else(|| steps.iter().find(|fold| fits(fold, 0.0))).unwrap_or_else(|| steps.last().expect("a foot always has a fold"));
    let left = match &chosen.total {
        Some(t) => {
            let area = total(out, t, chosen.short, last, &word, cx);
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
                let alone = folds(Some(&scope.text), None);
                let shown = alone.iter().filter_map(|fold| fold.scope.as_deref()).find(|s| scope_width(s, cx) <= above.width()).or_else(|| alone.last().and_then(|fold| fold.scope.as_deref())).unwrap_or(&scope.text);
                placed.scope = scoped(out, shown, &scope, above, total_part, cx);
            }
        }
        (None, Some(scope)) => placed.scope = scoped(out, chosen.scope.as_deref().unwrap_or(&scope.text), &scope, left_slot, total_part, cx),
        (None, None) if total_part => {
            let words = cx.shape(widget_data::frame::PART_NOT_RECORDED, f.foot_font, None);
            if words.width <= left_slot.width() {
                out.b.text(Key::of(("frame", "scope", "part")), Point::new(left_slot.x0.round(), baseline(left_slot.y0, left_slot.height(), &words)), &words, cx.ink(f.foot_ink));
                placed.scope = Some(Rect::new(left_slot.x0, left_slot.y0, left_slot.x0 + words.width, left_slot.y1));
            }
        }
        (None, None) => {}
    }
    (rest, placed)
}

fn scope_width(shown: &str, cx: &Ctx<'_>) -> f32 {
    let f = &cx.styles.frame;
    let keyed = widget_data::frame::keyed(shown);
    let width = |text: &str| cx.text.width(text, &cx.ty(f.foot_font));
    let parts = [(!keyed.own.is_empty()).then(|| width(keyed.own)), keyed.dash.then(|| width(NOT_RECORDED_KEY)), keyed.part.then_some(f.foot_dot_size)];
    let drawn: Vec<f32> = parts.into_iter().flatten().collect();
    drawn.iter().sum::<f32>() + f.foot_word_gap * drawn.len().saturating_sub(1) as f32
}

fn scoped<T: Hash + Clone>(out: &mut Out<T>, shown: &str, scope: &Scope, rect: Rect, total_part: bool, cx: &Ctx<'_>) -> Option<Rect> {
    let f = &cx.styles.frame;
    let room = rect.width().max(0.0);
    let keyed = widget_data::frame::keyed(shown);
    let cue = keyed.part && room >= f.foot_dot_size;
    let key = keyed.dash.then(|| cx.shape(NOT_RECORDED_KEY, f.foot_font, None)).filter(|k| k.width <= room);
    let reserved = if cue { f.foot_dot_size + f.foot_word_gap } else { 0.0 } + key.as_ref().map_or(0.0, |k| k.width + f.foot_word_gap);
    let t = cx.fit_whole(keyed.own, f.foot_font, (room - reserved).max(0.0));
    if t.width <= 0.0 && !cue && key.is_none() && !total_part {
        return None;
    }
    let after = |end: f32| if end > rect.x0 { end + f.foot_word_gap } else { rect.x0 };
    out.b.text(Key::of(("frame", "scope")), Point::new(rect.x0.round(), baseline(rect.y0, rect.height(), &t)), &t, cx.ink(f.foot_ink));
    let mut end = rect.x0 + t.width;
    if let Some(k) = key {
        let x = after(end);
        foot_word(Key::of(("frame", "scope", "key")), Point::new(x.round(), baseline(rect.y0, rect.height(), &k)), &k, cx, out);
        end = x + k.width;
    }
    if cue {
        let x = after(end);
        partial_mark(out, Key::of(("frame", "scope", "dot")), x, rect, f, cx);
        end = x + f.foot_dot_size;
    }
    if cue || total_part {
        let words = cx.shape(widget_data::frame::PART_NOT_RECORDED, f.foot_font, None);
        let x = after(end);
        if x + words.width <= rect.x1 {
            out.b.text(Key::of(("frame", "scope", "part")), Point::new(x.round(), baseline(rect.y0, rect.height(), &words)), &words, cx.ink(f.foot_ink));
            end = x + words.width;
        }
    }
    let area = Rect::new(rect.x0, rect.y0, end, rect.y1);
    let node = Node::new(Key::of(("frame", "scope", "said")), Role::Label, area).name(scope.text.clone());
    if t.truncated || shown != scope.text || scope.note.is_some() {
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

type FootWord = (String, scene_style::TypeStyle, ShapedText);

fn total_width(total: &Total, short: bool, word: &impl Fn(&str, scene_style::TypeStyle) -> ShapedText, cx: &Ctx<'_>) -> f32 {
    let f = &cx.styles.frame;
    let words = total.words(short);
    let cue = total.lower().map_or(0.0, |_| f.foot_dot_size + f.foot_word_gap);
    words.iter().map(|(t, strong)| word(t, cx.ty(if *strong { f.foot_figure_font } else { f.foot_font })).width).sum::<f32>() + f.foot_word_gap * words.len().saturating_sub(1) as f32 + cue
}

fn total<T: Hash + Clone>(out: &mut Out<T>, total: &Total, short: bool, rect: Rect, word: &impl Fn(&str, scene_style::TypeStyle) -> ShapedText, cx: &Ctx<'_>) -> Rect {
    let f = &cx.styles.frame;
    let words = total.words(short);
    let gap = f.foot_word_gap;
    let dot = total.lower().map_or(0.0, |_| f.foot_dot_size + gap);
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
    let start = (rect.x1 - dot - w).max(rect.x0);
    let mut x = start;
    for (n, (t, strong)) in shaped.into_iter().enumerate() {
        let tw = t.width;
        out.b.text(Key::of(("frame", "total", n)), Point::new(x.round(), baseline(rect.y0, rect.height(), &t)), &t, cx.ink(if strong { f.foot_figure_ink } else { f.foot_ink }));
        x += tw + gap;
    }
    let area = Rect::new(start, rect.y0, rect.x1, rect.y1);
    if total.lower().is_some() {
        partial_mark(out, Key::of(("frame", "total", "dot")), rect.x1 - f.foot_dot_size, rect, f, cx);
    }
    out.hit_frame(FrameControl::Total, area);
    let said = total.said();
    out.node(Node::new(Key::of(("frame", "total", "said")), Role::Label, area).name(TOTAL.to_owned()).value(said.clone(), said));
    area
}

fn partial_mark<T: Hash + Clone>(out: &mut Out<T>, key: Key, x: f32, row: Rect, f: &scene_style::FrameStyle, cx: &Ctx<'_>) -> Rect {
    let d = f.foot_dot_size;
    let r = Rect::from_size(x.round(), (row.y0 + f32::midpoint(row.height(), -d)).round(), d, d);
    crate::paint::partial_cue(out, key, r, cx.ink(f.foot_dot_mark), cx);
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
        let spain = widget_data::frame::CountryChip { label: "Nationalist Spain".into(), art: Some(crate::Art::new(format!("{}SPR", crate::art::FLAG_PREFIX), "SPR")), count: None, shown: None };
        let followed = FrameContent { country: Some(spain), time: Some(TimeChip::Live { playing: false }), measure: None, campaign: None, ..pinned };
        assert_eq!(dropped(&followed, &laid(true, true)), None, "a folded chip that follows the top bar's country says nothing new");
        let pinned_country = FrameContent { country: Some(widget_data::frame::CountryChip { label: "United Kingdom \u{b7} Pinned".into(), art: Some(crate::Art::new(format!("{}ENG", crate::art::FLAG_PREFIX), "ENG")), count: None, shown: None }), ..followed.clone() };
        assert_eq!(dropped(&pinned_country, &laid(true, true)), Some(Scope { text: "United Kingdom \u{b7} Pinned".into(), note: None }), "a pinned country folded into Widget Settings is named in the foot");
        let group = FrameContent { country: Some(widget_data::frame::CountryChip { label: "Axis".into(), art: None, count: None, shown: None }), ..followed.clone() };
        assert_eq!(dropped(&group, &laid(true, true)), Some(Scope { text: "Axis".into(), note: None }), "and so is a faction");
        let top = FrameContent { country: Some(widget_data::frame::CountryChip { label: "Top 10".into(), art: Some(crate::icons::Icon::Globe.art()), count: Some(10), shown: None }), ..followed };
        assert_eq!(dropped(&top, &laid(true, true)), None, "a Top chip is the scope the foot already counts");
    }

    #[test]
    fn the_foot_never_repeats_the_title_or_a_chip_the_header_shows() {
        use super::{FrameContent, FrameControl, FrameLayout, Look, Placed, Scope, header_words, said_once};
        let rect = scene_marks::Rect::new(0.0, 0.0, 10.0, 10.0);
        let chip = |control, label: Option<&str>| Placed { control, rect, hit: rect, look: Look::Chip { text: Some(scene_marks::ShapedText::default()), flag: None, chevron: true, mark: None, glyph: None, date: None }, name: String::new(), label: label.map(str::to_owned) };
        let laid = FrameLayout { width: 300.0, height: 200.0, stage: 0, body: rect, grip: None, icon: None, back: None, title: None, measure: Some(chip(FrameControl::Measure, None)), summary: None, controls: vec![chip(FrameControl::Country, Some("Axis"))], folded: Vec::new() };
        let content = FrameContent { title: "Faction Pooled Strength".into(), measure: Some("Factories".into()), ..FrameContent::default() };
        let header = header_words(&content, &laid);
        let scope = |text: &str| Some(Scope { text: text.into(), note: None });
        assert_eq!(said_once(scope("Axis"), &header), None, "a foot that only repeats the header's chip says nothing");
        assert_eq!(said_once(scope("Top 10 Of 74 Countries \u{b7} Factories"), &header), scope("Top 10 Of 74 Countries"), "the measure the header names is not said again under the picture");
        assert_eq!(said_once(scope("Top 10 By Factories \u{b7} Aircraft"), &header), scope("Top 10 \u{b7} Aircraft"), "nor as the sort a count is ranked by");
        assert_eq!(said_once(scope("Faction Pooled Strength \u{b7} 7 Resources"), &header), scope("7 Resources"), "nor the title");
        let folded = FrameLayout { measure: None, controls: Vec::new(), ..laid };
        assert_eq!(said_once(scope("Axis \u{b7} Factories"), &header_words(&content, &folded)), scope("Axis \u{b7} Factories"), "what the header folded away is said in the foot");
    }

    #[test]
    fn a_foot_folds_by_whole_phrases_in_one_order_and_never_folds_its_part_not_recorded_key_away() {
        use super::{Fold, Total, folds};
        let total = |unit: Option<&str>| Total { value: crate::Value::known(crate::Fixed::integer(1_081)), format: crate::Format::Integer, unit: unit.map(std::sync::Arc::from), out: None };
        let said = |steps: Vec<Fold>| steps.into_iter().map(|f| (f.scope.unwrap_or_default(), f.total.and_then(|t| t.unit.map(|u| u.to_string())), f.short)).collect::<Vec<_>>();
        let step = |scope: &str, unit: Option<&str>, short: bool| (scope.to_owned(), unit.map(str::to_owned), short);
        assert_eq!(
            said(folds(Some("Top 10 Of 369 Countries \u{b7} By Factories"), Some(&total(Some("Factories In All 369"))))),
            [
                step("Top 10 Of 369 Countries \u{b7} By Factories", Some("Factories In All 369"), false),
                step("Top 10 Of 369 Countries \u{b7} By Factories", Some("Factories"), false),
                step("Top 10 Of 369 \u{b7} By Factories", Some("Factories"), false),
                step("Top 10 \u{b7} By Factories", Some("Factories"), false),
                step("Top 10 \u{b7} By Factories", Some("Factories"), true),
                step("Top 10", Some("Factories"), true),
            ],
            "the Total drops its In All tail, the scope its noun and then its Of, the Total's figure shortens, and the scope's later phrases go last"
        );
        assert_eq!(
            said(folds(Some("Number Of Ships \u{b7} Top 10 Of 74 Countries"), Some(&total(Some("Ships"))))),
            [
                step("Number Of Ships \u{b7} Top 10 Of 74 Countries", Some("Ships"), false),
                step("Number Of Ships \u{b7} Top 10 Of 74", Some("Ships"), false),
                step("Number Of Ships \u{b7} Top 10", Some("Ships"), false),
                step("Number Of Ships \u{b7} Top 10", Some("Ships"), true),
                step("Top 10", Some("Ships"), true),
            ],
            "a count after the family's own words folds in place, and the other phrases go before it"
        );
        let keyed = said(folds(Some("Top 10 Of 74 Countries \u{b7} Part Not Recorded"), Some(&total(Some("In All 74")))));
        assert!(keyed.iter().all(|(scope, ..)| scope.ends_with("Part Not Recorded")), "a key is never folded away: {keyed:?}");
        assert_eq!(keyed[1].1, None, "a Total with only its tail for a unit keeps no unit");
        assert_eq!(said(folds(Some("Every Country"), None)), [step("Every Country", None, false), step("Every Country", None, true)], "a scope that is not a count has nothing to fold");
    }

    #[test]
    fn a_total_keeps_its_full_figure_while_it_fits_and_the_foot_says_part_not_recorded_once_where_there_is_room() {
        use super::{FootContent, Scope, Total, foot};
        use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
        let (tokens, styles, text) = (Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE), FamilyStyles::at(Scale::ONE), crate::testing::MonoMeasure { em: 0.55 });
        let cx = crate::Ctx::new(&tokens, &styles, &text, 0);
        let partial = crate::Value::partial(crate::Fixed::integer(1_081), crate::Reason::from("Gaps"), crate::Bound::AtLeast);
        let total = Total { value: partial, format: crate::Format::Integer, unit: Some("States".into()), out: None };
        let scope = Scope { text: "Top 10 Of 369 Countries".into(), note: None };
        let laid = |width: f32, scope: &Scope, total: Option<&Total>| {
            let mut out: crate::Out<()> = crate::Out::new();
            let content = FootContent { title: "Territory", path: None, share: None, scope: Some(scope), total, part: None, dash: None };
            let (_, placed) = foot(&mut out, &content, scene_marks::Rect::new(0.0, 0.0, width, 100.0), None, &cx);
            (out.foot_words.iter().map(|(t, ..)| t.clone()).collect::<Vec<_>>(), placed.scope.map_or(0.0, |r| r.width()))
        };
        let drawn = |width: f32| laid(width, &scope, Some(&total)).0;
        let compact = drawn(280.0);
        assert!(compact.iter().any(|w| w.contains("1,081")), "a compact foot keeps the full figure while it fits: {compact:?}");
        assert!(!compact.iter().any(|w| w.contains("Not Recorded")), "the Total marks its lower bound by its cue alone: {compact:?}");
        let narrow = drawn(120.0);
        assert!(narrow.iter().any(|w| w.contains("1.08K")), "only a foot too narrow for the figure shortens it: {narrow:?}");
        let words = cx.text.width(widget_data::frame::PART_NOT_RECORDED, &cx.ty(cx.styles.frame.foot_font));
        let (_, beside_total) = laid(900.0, &scope, Some(&total));
        let (_, plain) = laid(900.0, &scope, None);
        assert!(beside_total >= plain + words, "a roomy foot says Part Not Recorded once, in words, beside the scope: {beside_total} against {plain}");
        let keyed = Scope { text: format!("Top 10 Of 369 Countries \u{b7} {}", widget_data::frame::PART_NOT_RECORDED), note: Some("Gaps".into()) };
        let (_, roomy) = laid(900.0, &keyed, None);
        let (_, tight) = laid(cx.text.width("Top 10 Of 369 Countries", &cx.ty(cx.styles.frame.foot_font)) + 30.0, &keyed, None);
        assert!(roomy >= plain + words && tight < plain + words, "the cue carries its words where they fit, and stands alone where they do not: {roomy} {tight} {plain}");
        let mut out: crate::Out<()> = crate::Out::new();
        let bare = FootContent { title: "Territory", path: None, share: None, scope: None, total: Some(&total), part: None, dash: None };
        let (_, placed) = foot(&mut out, &bare, scene_marks::Rect::new(0.0, 0.0, 600.0, 100.0), None, &cx);
        assert!(placed.scope.is_some_and(|r| (r.width() - words).abs() < 0.5), "a foot with no scope still says Part Not Recorded beside a partial Total: {:?}", placed.scope);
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

use std::collections::HashMap;

use egui::Id;
use scene_marks::{Rect, TextMeasure};
use scene_style::{Tokens, TypeRole};
use taffy::prelude::*;
use widget_core::list::Rail;

use super::{Kind, Lines, Node};

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub key: Id,
    pub kind: Kind,
    pub rect: Rect,
    pub clip: Option<Rect>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scrolled {
    pub id: Id,
    pub view: Rect,
    pub content: f32,
    pub offset: f32,
    pub across: f32,
    pub offset_across: f32,
}

pub fn across_id(id: Id) -> Id {
    id.with("scroll across")
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Laid {
    pub items: Vec<Placed>,
    pub size: (f32, f32),
    pub scrolls: Vec<Scrolled>,
    index: HashMap<Id, usize>,
}

impl Laid {
    pub fn get(&self, key: Id) -> Option<&Placed> {
        self.index.get(&key).and_then(|&at| self.items.get(at))
    }

    pub fn shown(&self, key: Id) -> Option<Rect> {
        self.get(key).map(|placed| match placed.clip {
            Some(clip) => intersect(placed.rect, clip),
            None => placed.rect,
        })
    }

    pub fn scroll(&self, id: Id) -> Option<Scrolled> {
        self.scrolls.iter().find(|s| s.id == id).copied()
    }

    pub fn rails(&self, f: &scene_style::FrameStyle) -> impl Iterator<Item = (Id, Rail)> {
        let inset = f.rail_gap + f.rail_width;
        self.scrolls.iter().enumerate().flat_map(move |(at, s)| {
            let view = self.shown(s.id).unwrap_or(s.view);
            let down = s.content - s.view.height();
            let across = s.across - s.view.width();
            // The surface wraps the entire menu in the first scroll. Centre its rail in the
            // outer padding so it clears the row highlights. Nested lists reserve their own gap.
            let edge = if at == 0 { f32::midpoint(view.x1 + f.rail_width, self.size.0).min(self.size.0) } else { view.x1 };
            let rows = Rect::new(view.x0, view.y0, edge - inset, if across > 0.0 { view.y1 - inset } else { view.y1 });
            let columns = Rect::new(view.x0, view.y0, if down > 0.0 { view.x1 - inset } else { view.x1 }, view.y1 - inset);
            [
                Rail::down(rows, s.offset, down, f).map(|rail| (s.id, rail)),
                Rail::across(columns, s.offset_across, across, f).map(|rail| (across_id(s.id), rail)),
            ].into_iter().flatten()
        })
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Id> {
        self.items.iter().rev().find_map(|placed| {
            let (id, ..) = placed.kind.hit()?;
            let shown = placed.clip.map_or(placed.rect, |clip| intersect(placed.rect, clip));
            (x >= shown.x0 && x <= shown.x1 && y >= shown.y0 && y <= shown.y1 && shown.width() > 0.0 && shown.height() > 0.0).then_some(id)
        })
    }

    pub fn hits(&self) -> impl Iterator<Item = Id> + '_ {
        self.items.iter().filter_map(|placed| placed.kind.hit().map(|(id, ..)| id))
    }
}

pub fn intersect(a: Rect, b: Rect) -> Rect {
    let (x0, y0) = (a.x0.max(b.x0), a.y0.max(b.y0));
    Rect::new(x0, y0, a.x1.min(b.x1).max(x0), a.y1.min(b.y1).max(y0))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub width: Option<f32>,
    pub min_width: f32,
    pub max: (f32, f32),
}

pub struct Text<'a> {
    pub tokens: &'a Tokens,
    pub measure: &'a dyn TextMeasure,
}

impl Text<'_> {
    fn line_height(&self, role: TypeRole) -> f32 {
        self.tokens.type_scale.get(role).line_height
    }

    fn width(&self, text: &str, role: TypeRole) -> f32 {
        self.measure.width(text, &self.tokens.type_scale.get(role)).ceil()
    }

    pub fn wrap(&self, text: &str, role: TypeRole, max_width: f32, most: usize, counts: bool) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        for paragraph in text.split('\n') {
            let mut line = String::new();
            let mut words = paragraph.split_whitespace().peekable();
            while let Some(word) = words.next() {
                let mut candidate = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
                if counts && let Some(count) = words.next_if(|part| part.starts_with('×')) {
                    candidate.push(' ');
                    candidate.push_str(count);
                }
                if !line.is_empty() && self.width(&candidate, role) > max_width {
                    let next = candidate.split_off(line.len() + 1);
                    lines.push(std::mem::replace(&mut line, next));
                } else {
                    line = candidate;
                }
            }
            lines.push(line);
        }
        if lines.len() > most {
            let rest = lines.split_off(most - 1).join(" ");
            lines.push(rest);
        }
        lines
    }

    pub fn path_lines<'a>(&self, path: &'a str, role: TypeRole, room: f32) -> Vec<&'a str> {
        let mut lines = Vec::new();
        let mut start = 0;
        let mut end = 0;
        for part in path.split_inclusive(['/', '\\']) {
            let next = end + part.len();
            if start < end && self.width(&path[start..next], role) > room {
                lines.push(&path[start..end]);
                start = end;
            }
            if self.width(part, role) > room {
                for (offset, ch) in part.char_indices() {
                    let at = end + offset;
                    if at > start && self.width(&path[start..at + ch.len_utf8()], role) > room {
                        lines.push(&path[start..at]);
                        start = at;
                    }
                }
            }
            end = next;
        }
        lines.push(&path[start..]);
        lines
    }

    fn mono(&self, text: &str, wrap: bool, known: Size<Option<f32>>, available: Size<AvailableSpace>) -> Size<f32> {
        let style = &self.tokens.diagnostics;
        let measure = |line: &str| self.measure.width(line, style).ceil();
        let widest = text.split('\n').map(measure).fold(0.0, f32::max);
        let room = match available.width {
            AvailableSpace::Definite(w) => w,
            AvailableSpace::MinContent if wrap => 0.0,
            AvailableSpace::MinContent | AvailableSpace::MaxContent => widest,
        };
        let width = known.width.unwrap_or_else(|| if wrap { widest.min(room.max(0.0)) } else { widest });
        let lines = mono_lines(text, wrap, width.max(1.0), &measure).len().max(1);
        Size { width, height: known.height.unwrap_or(lines as f32 * style.line_height) }
    }

    fn size(&self, text: &str, role: TypeRole, lines: Lines, known: Size<Option<f32>>, available: Size<AvailableSpace>, wrap_at: f32) -> Size<f32> {
        let full = self.width(text, role);
        let line = self.line_height(role);
        let wraps = matches!(lines, Lines::Wrap(_)) || matches!(lines, Lines::Counts(n, _) if n > 1);
        let room = match available.width {
            AvailableSpace::Definite(w) => w,
            AvailableSpace::MinContent if lines == Lines::Path => 0.0,
            AvailableSpace::MinContent if wraps => text.split_whitespace().map(|word| self.width(word, role)).fold(0.0, f32::max),
            AvailableSpace::MaxContent if wraps && wrap_at > 0.0 => full.min(wrap_at),
            AvailableSpace::MinContent | AvailableSpace::MaxContent => full,
        };
        let width = known.width.unwrap_or_else(|| full.min(room.max(0.0)));
        let height = match lines {
            Lines::One => line,
            Lines::Path => self.path_lines(text, role, width.max(1.0)).len() as f32 * line,
            Lines::Wrap(most) | Lines::Counts(most, _) => self.wrap(text, role, width.max(1.0), most.max(1), matches!(lines, Lines::Counts(..))).len().max(1) as f32 * line,
        };
        Size { width, height: known.height.unwrap_or(height) }
    }
}

pub fn mono_lines(text: &str, wrap: bool, room: f32, width: &dyn Fn(&str) -> f32) -> Vec<String> {
    if !wrap {
        return text.split('\n').map(str::to_owned).collect();
    }
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let indent: String = paragraph.chars().take_while(|ch| ch.is_whitespace()).collect();
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let candidate = if line.is_empty() { format!("{indent}{word}") } else { format!("{line} {word}") };
            if width(&candidate) <= room {
                line = candidate;
                continue;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            let mut pieces = word_pieces(word, room - width(&indent), width);
            let last = pieces.pop().unwrap_or_default();
            lines.extend(pieces.into_iter().map(|piece| format!("{indent}{piece}")));
            line = format!("{indent}{last}");
        }
        lines.push(line);
    }
    lines
}

fn word_pieces<'a>(word: &'a str, room: f32, width: &dyn Fn(&str) -> f32) -> Vec<&'a str> {
    let mut pieces = Vec::new();
    let mut rest = word;
    while width(rest) > room {
        let ends = rest.char_indices().map(|(at, ch)| at + ch.len_utf8());
        let fits = ends.clone().take_while(|end| width(&rest[..*end]) <= room).last().or_else(|| ends.clone().next()).unwrap_or(rest.len());
        let cut = rest[..fits].rfind(['/', '\\', '.', '_', '-']).filter(|at| *at > 0).map(|at| at + 1).unwrap_or(fits);
        if cut >= rest.len() {
            break;
        }
        pieces.push(&rest[..cut]);
        rest = &rest[cut..];
    }
    pieces.push(rest);
    pieces
}

pub fn lay_out(nodes: &[Node], bounds: Bounds, text: &Text<'_>, offsets: &dyn Fn(Id) -> f32) -> Laid {
    let mut tree: TaffyTree<usize> = TaffyTree::new();
    let mut ids: Vec<NodeId> = Vec::with_capacity(nodes.len());
    let mut children: Vec<Vec<NodeId>> = vec![Vec::new(); nodes.len()];
    for (at, node) in nodes.iter().enumerate() {
        let made = if matches!(node.kind, Kind::Text { .. } | Kind::Mono { .. } | Kind::Fading { .. }) { tree.new_leaf_with_context(node.style.clone(), at) } else { tree.new_leaf(node.style.clone()) };
        let Ok(id) = made else { return Laid::default() };
        ids.push(id);
        if let Some(parent) = node.parent {
            children[parent].push(id);
        }
    }
    for (at, kids) in children.iter().enumerate() {
        if !kids.is_empty() && tree.set_children(ids[at], kids).is_err() {
            return Laid::default();
        }
    }
    let Some(&root) = ids.first() else { return Laid::default() };
    if let Ok(mut style) = tree.style(root).cloned() {
        style.size.width = bounds.width.map_or(Dimension::auto(), length);
        style.min_size.width = length(bounds.min_width.min(bounds.max.0));
        style.max_size = Size { width: length(bounds.max.0), height: length(bounds.max.1) };
        let _ = tree.set_style(root, style);
    }
    let available = Size { width: AvailableSpace::MaxContent, height: AvailableSpace::MaxContent };
    let measured = tree.compute_layout_with_measure(root, available, |inputs, _, context, style| {
        let at = context.map(|at| *at);
        taffy::compute_leaf_layout(inputs, style, |_, _| 0.0, |known, available| match at.and_then(|at| nodes.get(at)).map(|node| &node.kind) {
            Some(Kind::Text { text: words, role, lines, .. }) => text.size(words, *role, *lines, known, available, bounds.width.unwrap_or(bounds.min_width)),
            Some(Kind::Mono { text: words, wrap, .. }) => text.mono(words, *wrap, known, available),
            Some(Kind::Fading { text: words, role, .. }) => text.size(words, *role, crate::menu::Lines::One, known, available, 0.0),
            _ => Size::ZERO,
        })
    });
    if measured.is_err() {
        return Laid::default();
    }
    let mut laid = Laid::default();
    let mut shift: Vec<f32> = vec![0.0; nodes.len()];
    let mut shift_x: Vec<f32> = vec![0.0; nodes.len()];
    let mut clips: Vec<Option<Rect>> = vec![None; nodes.len()];
    for (at, node) in nodes.iter().enumerate() {
        let Ok(l) = tree.layout(ids[at]) else { continue };
        let (ox, oy) = node.parent.map_or((0.0, 0.0), |p| (laid.items[p].rect.x0 + shift_x[p], laid.items[p].rect.y0 + shift[p]));
        let rect = match (&node.kind, node.parent) {
            (Kind::Span { .. }, Some(p)) => laid.items[p].rect.translate(shift_x[p], shift[p]),
            _ => Rect::new(ox + l.location.x, oy + l.location.y, ox + l.location.x + l.size.width, oy + l.location.y + l.size.height),
        };
        let clip = node.parent.and_then(|p| clips[p]);
        if let Kind::Scroll { id } = node.kind {
            let inner = children[at].first().and_then(|&inner| tree.layout(inner).ok());
            let content = inner.map_or(l.size.height, |inner| inner.size.height);
            let offset = offsets(id).clamp(0.0, (content - l.size.height).max(0.0));
            let sideways = node.style.overflow.x == taffy::Overflow::Scroll;
            let across = if sideways { inner.map_or(l.size.width, |inner| inner.size.width) } else { l.size.width };
            let offset_across = if sideways { offsets(across_id(id)).clamp(0.0, (across - l.size.width).max(0.0)) } else { 0.0 };
            shift[at] = -offset;
            shift_x[at] = -offset_across;
            let mut view = rect;
            if node.parent == Some(0) && let Some(outer) = clip {
                if !sideways {
                    view.x0 = outer.x0;
                    view.x1 = outer.x1;
                }
                if offset == 0.0 {
                    view.y0 = outer.y0;
                }
                if offset + l.size.height >= content {
                    view.y1 = outer.y1;
                }
            }
            clips[at] = Some(clip.map_or(view, |outer| intersect(view, outer)));
            laid.scrolls.push(Scrolled { id, view: rect, content, offset, across, offset_across });
        } else {
            clips[at] = clip.or_else(|| node.parent.is_none().then_some(rect));
        }
        laid.index.insert(node.key, at);
        laid.items.push(Placed { key: node.key, kind: node.kind.clone(), rect, clip });
    }
    laid.size = laid.items.first().map_or((0.0, 0.0), |root| (root.rect.width(), root.rect.height()));
    laid
}

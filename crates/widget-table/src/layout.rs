use std::collections::BTreeMap;
use widget_core::hash::HashMap;
use std::sync::Arc;

use scene_marks::{Color, Point, Rect, ShapedText, Stamp, Tween};
use scene_style::{ColourRole, Density, TableStyle, TypeRole};
use widget_core::ctx::{Ctx, FlagSet, baseline};
use widget_core::date::format_date_range;
use widget_core::model::{Darkness, RowKey};
use widget_core::series::{Dealt, SeriesColours};
use widget_core::natural::Natural;
use widget_core::stamp;
use widget_core::value::Direction;
use widget_core::{Art, ListState, Previous, Rows, Shown, Text};

use crate::cells::{self, CellCx};
use crate::choices::Choices;
use crate::facts::Field;
use crate::family::TableFamily;
use crate::fit::{self, Col, Fit};
use crate::model::{Gap, INFO, Kind, Store, TableCell, TableModel};
use crate::order::{self, Line, LineId, LineKind, Ordered, Scale};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TableTarget {
    Row(RowKey),
    Cell(RowKey, Arc<str>),
    Toggle(RowKey),
    Collect(RowKey),
    Head(Arc<str>),
    HeadTool(Arc<str>, HeadTool),
    Edge(Arc<str>),
    Group { pane: u16, group: Option<Arc<str>> },
    Gap { pane: u16, first: i32 },
    Fresh,
    Columns,
}

impl TableTarget {
    pub(crate) fn of_line(id: &LineId) -> TableTarget {
        match id {
            LineId::Row(k) => TableTarget::Row(k.clone()),
            LineId::Group { pane, group } => TableTarget::Group { pane: *pane, group: group.clone() },
            LineId::Gap { pane, first } => TableTarget::Gap { pane: *pane, first: *first },
        }
    }

    pub fn row(&self) -> Option<&RowKey> {
        match self {
            TableTarget::Row(k) | TableTarget::Cell(k, _) | TableTarget::Toggle(k) | TableTarget::Collect(k) => Some(k),
            _ => None,
        }
    }

    pub(crate) fn is_action(&self) -> bool {
        matches!(self, TableTarget::Collect(_))
    }

    pub fn column(&self) -> Option<&Arc<str>> {
        match self {
            TableTarget::Cell(_, c) | TableTarget::Head(c) | TableTarget::HeadTool(c, _) | TableTarget::Edge(c) => Some(c),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HeadTool {
    Baseline,
    Remove,
}

impl HeadTool {
    pub const fn label(self) -> &'static str {
        match self {
            HeadTool::Baseline => SET_AS_BASELINE,
            HeadTool::Remove => REMOVE,
        }
    }
}

pub(crate) const SET_AS_BASELINE: &str = "Set As Baseline";
pub const REMOVE: &str = "Remove";
pub const COMPARE: &str = "Compare";
pub(crate) const COMPARING: &str = "Comparing";

#[derive(Clone, Debug, PartialEq)]
pub struct More {
    pub rect: Rect,
    pub count: usize,
    pub text: ShapedText,
    pub chevron: Rect,
}

impl More {
    pub(crate) fn text_label(&self) -> String {
        columns_label(self.count)
    }
}

pub(crate) fn columns_label(count: usize) -> String {
    format!("+{count} {}", widget_core::format::plural(count, "Column", "Columns"))
}

fn chip_label(count: usize) -> String {
    format!("+{count}")
}

fn chip_width(text: f32, cx: &Ctx<'_>) -> f32 {
    let pad = cx.space(scene_style::SpaceRole::Xs);
    (pad + text + cx.space(scene_style::SpaceRole::Hair) + cx.styles.table.glyph_size + pad).ceil().max(cx.styles.table.action_height)
}

fn chip_room(count: usize, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    chip_width(cx.text.width(&chip_label(count), &cx.ty(st.head_font)), cx) + st.row_margin_x
}

pub(crate) fn more_room(model: &TableModel, choices: &Choices, cx: &Ctx<'_>) -> f32 {
    chip_room(choices.visible(model).len(), cx)
}

fn more(fit: &Fit, row: Rect, pane: &PaneGeo, cx: &Ctx<'_>) -> More {
    let st = &cx.styles.table;
    let count = fit.hidden.len();
    let text = cx.shape(&chip_label(count), st.head_font, None);
    let width = chip_width(text.width, cx);
    let height = st.action_height.min(row.height());
    let x1 = pane.x + pane.width - st.row_margin_x;
    let y0 = (row.y0 + f32::midpoint(row.height(), -height)).round();
    let rect = Rect::new((x1 - width).ceil(), y0, x1.round(), y0 + height);
    let s = st.glyph_size.min(height);
    let chevron = Rect::from_size((rect.x1 - cx.space(scene_style::SpaceRole::Xs) - s).round(), (y0 + f32::midpoint(height, -s)).round(), s, s);
    More { rect, count, text, chevron }
}

fn cue_clear_of(head: Head, chip: Rect, cx: &Ctx<'_>) -> Head {
    let half = f32::midpoint(cx.styles.table.sort_arrow_width, 0.0);
    if head.cue.is_some() && head.arrow_x + half > chip.x0 && head.arrow_x - half < chip.x1 { Head { cue: None, ..head } } else { head }
}

fn pane_title(model: &TableModel, index: usize, room: f32, names: FlagSet, cx: &Ctx<'_>) -> Option<(ShapedText, Option<Art>, Color)> {
    let st = &cx.styles.table;
    model.spec().panes.get(index).map(|pane| {
        let f = cells::name_of(&pane.title);
        let ink = if f.look.is_missing() { cx.ink(st.secondary_ink) } else { cx.ink(st.primary_ink) };
        (cx.fit_name(&f.drawn, TypeRole::BodyStrong, room - st.flag_w - st.flag_gap, pane.art.as_ref().is_some_and(Art::is_flag), names), pane.art.clone(), ink)
    })
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableState {
    pub list: ListState<TableTarget>,
    pub sort: Option<(Arc<str>, Direction)>,
    pub open: Arc<BTreeMap<RowKey, bool>>,
    pub top: Option<u32>,
    pub cell: Option<Arc<str>>,
    pub scroll_x: f32,
    pub seen: Option<u64>,
    pub choices: Arc<Choices>,
    pub resizing: Option<Resize>,
    pub dragging: Option<SubjectDrag>,
    pub anchor: Option<Anchor>,
    pub forms: Arc<fit::Held>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Anchor {
    pub key: RowKey,
    pub top: f32,
    pub scroll: f32,
    pub newest: Option<i32>,
}

pub fn newest(model: &TableModel) -> Option<i32> {
    (0..model.len()).filter(|&r| model.rows.info(r).parent.is_none()).filter_map(|r| model.rows.info(r).hour).max()
}

impl TableState {
    pub fn resize_column(&self) -> Option<&str> {
        match (&self.resizing, &self.list.hover) {
            (Some(drag), _) => Some(&drag.column),
            (_, Some(TableTarget::Edge(key))) => Some(key),
            _ => None,
        }
    }

    pub fn saved(&self) -> crate::choices::Saved {
        let choices = if self.choices.opened { Arc::new(crate::choices::Choices { opened: false, ..(*self.choices).clone() }) } else { self.choices.clone() };
        crate::choices::Saved { choices, sort: self.sort.clone() }
    }

    pub fn with_saved(&self, saved: &crate::choices::Saved) -> TableState {
        let choices = if self.choices.opened == saved.choices.opened { saved.choices.clone() } else { Arc::new(crate::choices::Choices { opened: self.choices.opened, ..(*saved.choices).clone() }) };
        TableState { choices, sort: saved.sort.clone(), resizing: None, dragging: None, ..self.clone() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Resize {
    pub column: Arc<str>,
    pub from: f32,
    pub width: f32,
    pub before: Arc<Choices>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SubjectDrag {
    pub column: Arc<str>,
    pub start: Point,
    pub at: Point,
    pub moved: bool,
}

impl SubjectDrag {
    pub(crate) fn destination<'a>(&self, l: &'a TableLayout, model: &TableModel) -> Option<&'a Head> {
        if !l.head?.contains(self.at) {
            return None;
        }
        let mut subjects = l.heads.iter().filter(|head| model.look(head.column).subject.is_some());
        if self.at.x < l.panes.first()?.x + l.fit.pinned_w {
            return subjects.next();
        }
        subjects.find(|head| head.rect.contains(self.at))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Fill { rect: Tween<Rect>, colour: Color, radius: f32, is_bar: bool },
    Ring { rect: Rect, colour: Color, width: f32, radius: f32 },
    Focus { rect: Rect },
    Rule { rect: Rect, role: ColourRole },
    Hatch { rect: Rect },
    Patch { rect: Rect },
    Art { rect: Rect, art: Art, radius: f32, alone: bool },
    TrimmedArt { rect: Rect, art: Art },
    Line { from: Point, to: Point, width: f32, colour: Color },
    Sector { centre: Point, radius: f32, angles: (f32, f32), colour: Color },
    Text { origin: Point, text: ShapedText, ink: Color },
    Icon { rect: Rect, icon: widget_core::icons::Icon, ink: Color },
    Shown { field: Field, shown: Shown },
}

impl Mark {
    pub fn is_text(&self) -> bool {
        matches!(self, Mark::Text { .. })
    }

    pub(crate) fn is_shown(&self) -> bool {
        matches!(self, Mark::Shown { .. })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spoken {
    pub column: usize,
    pub rect: Rect,
    pub label: String,
    pub printed: String,
    pub spoken: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CellOut {
    pub column: usize,
    pub pinned: bool,
    pub marks: Vec<Mark>,
    pub areas: Vec<(TableTarget, Rect)>,
    pub spoken: Option<Spoken>,
    pub art: Vec<(Field, Arc<str>)>,
    pub partial: bool,
    pub sub_whole: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacedKind {
    Row,
    Group,
    Gap,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub line: usize,
    pub pane: usize,
    pub kind: PlacedKind,
    pub id: LineId,
    pub key: RowKey,
    pub row: Option<usize>,
    pub top: f32,
    pub height: f32,
    pub ghost: bool,
    pub held: bool,
    pub marks: Vec<(u16, Mark)>,
    pub scrolled: Vec<(u16, Mark)>,
    pub areas: Vec<(TableTarget, Rect)>,
    pub outs: Vec<CellOut>,
    pub name: String,
    pub rank: u32,
    pub level: u32,
    pub open: Option<bool>,
    pub hour: Option<i32>,
    pub cx: Option<RowCx>,
    pub stamp: Stamp,
    pub selected: Option<Rect>,
    pub lit: Option<Rect>,
    pub collect: Option<(Rect, bool)>,
    pub said: widget_core::tooltip::Seen,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RowCx {
    pub x: f32,
    pub width: f32,
    pub height: f32,
    pub ghost: bool,
    pub rank: u32,
    pub tied: bool,
    pub unranked: bool,
    pub next_rank: Option<u32>,
    pub level: u32,
    pub open: Option<bool>,
    pub followed: bool,
    pub hovered: bool,
    pub pointed: Option<TableTarget>,
    pub focused: bool,
    pub cell_focus: Option<usize>,
    pub new_day: bool,
    pub rule: bool,
    pub series: Option<Option<u8>>,
    pub heading: bool,
    pub quiet: Vec<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    pub column: usize,
    pub rect: Rect,
    pub icon: Option<(Rect, Art)>,
    pub text: ShapedText,
    pub x: f32,
    pub arrow_x: f32,
    pub ink: Color,
    pub sorted: Option<Direction>,
    pub sortable: bool,
    pub cue: Option<Direction>,
    pub parts: Vec<(f32, ShapedText)>,
    pub subject_prefix: Vec<ShapedText>,
    pub tools: Vec<(HeadTool, Rect)>,
    pub scrolled: bool,
    pub whole: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Geometry {
    pub base: f32,
    pub specials: Vec<(u32, f32, f32)>,
    pub count: usize,
    pub lead: f32,
    pub trail: f32,
}

impl Geometry {
    fn special(&self, i: usize) -> Result<usize, usize> {
        self.specials.binary_search_by_key(&(i as u32), |s| s.0)
    }

    pub fn top(&self, i: usize) -> f32 {
        let before = match self.special(i) {
            Ok(k) | Err(k) => k,
        };
        let extra = before.checked_sub(1).map_or(0.0, |k| {
            let (_, h, cum) = self.specials[k];
            cum + h - self.base
        });
        self.lead + i as f32 * self.base + extra
    }

    pub fn height(&self, i: usize) -> f32 {
        self.special(i).map_or(self.base, |k| self.specials[k].1)
    }

    pub fn extent(&self) -> f32 {
        self.top(self.count) + self.trail
    }

    pub fn band(&self, y: f32, extent: f32) -> (f32, f32) {
        let rows_end = self.top(self.count);
        if y >= self.lead && y < rows_end {
            let i = self.first_below(y);
            return (self.top(i), self.height(i));
        }
        let from = if y < self.lead { 0.0 } else { rows_end };
        let top = (from + ((y - from) / self.base.max(1.0)).floor() * self.base).max(from);
        (top, self.base.min(extent - top).max(0.0))
    }

    pub(crate) fn first_below(&self, y: f32) -> usize {
        let (mut lo, mut hi) = (0usize, self.count);
        while lo < hi {
            let mid = usize::midpoint(lo, hi);
            if self.top(mid) + self.height(mid) <= y {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PaneGeo {
    pub index: usize,
    pub x: f32,
    pub width: f32,
    pub lines: std::ops::Range<usize>,
    pub pick: Option<Vec<u32>>,
    pub geo: Geometry,
    pub ghost: Option<usize>,
    pub nothing: Option<widget_core::body::Empty>,
    pub title: Option<(ShapedText, Option<Art>, Color)>,
}

impl PaneGeo {
    pub fn line(&self, local: usize) -> usize {
        self.pick.as_ref().map_or(self.lines.start + local, |p| p[local] as usize)
    }

    pub fn local(&self, line: usize) -> Option<usize> {
        match &self.pick {
            None => self.lines.contains(&line).then(|| line - self.lines.start),
            Some(p) => u32::try_from(line).ok().and_then(|l| p.binary_search(&l).ok()),
        }
    }
}

fn fitted_foot(model: &TableModel, state: &TableState, top: Option<u32>, fit: &Fit, cx: &Ctx<'_>) -> Option<widget_core::frame::Foot> {
    if crate::feed::of(model).is_some() {
        return None;
    }
    let headed = sorted_column(model, state).is_some_and(|sorted| fit.cols.iter().any(|c| c.column == sorted && heads_unit(model, c, cx)));
    (headed || top != state.top.or(model.spec().top)).then(|| foot_with_top(model, state, top, headed))
}

fn heads_unit(model: &TableModel, c: &Col, cx: &Ctx<'_>) -> bool {
    let (x0, x1) = c.inner();
    let room = (x1 - x0 - cx.styles.table.sort_arrow_width).max(0.0);
    model.spec().head && *crate::fit::head_label(model, c.column, room, cx) != *model.columns()[c.column].label
        && head_unit(&model.columns()[c.column].label, model.look(c.column).unit.as_deref()).is_some_and(|unit| crate::fit::head_label(model, c.column, room, cx).contains(unit))
}

fn sorted_column(model: &TableModel, state: &TableState) -> Option<usize> {
    order::effective_sort(model.spec(), order::wanted(model, &state.sort)).map(|(c, _)| usize::from(c))
}

pub fn foot(model: &TableModel, state: &TableState) -> widget_core::frame::Foot {
    foot_with_top(model, state, state.top.or(model.spec().top), false)
}

fn foot_with_top(model: &TableModel, state: &TableState, top: Option<u32>, headed: bool) -> widget_core::frame::Foot {
    use widget_core::frame::{Foot, Phrase, Scope};
    let spec = model.spec();
    if model.is_empty() || crate::feed::of(model).is_some() || spec.summary.is_some() {
        return Foot::total(spec.total.clone());
    }
    let rows = if spec.picks.is_some() {
        spec.looks.iter().filter(|look| look.subject.is_some()).count()
    } else {
        (0..model.rows.len()).filter(|&row| counted(model, row)).count()
    };
    let effective = order::effective_sort(spec, order::wanted(model, &state.sort));
    let sorted = effective.map(|(c, _)| usize::from(c));
    let lowest = effective.is_some_and(|(c, direction)| direction == Direction::Ascending && !model.look(usize::from(c)).kind.text_like());
    let (words, unit) = foot_words(model, rows, sorted, top, lowest);
    let counted = spec.end_note.as_ref().filter(|_| spec.picks.is_some() || top != state.top.or(spec.top)).map(|_| counted_words(model, rows, top, lowest));
    let unit = unit.filter(|_| spec.total.is_none() && (!headed || spec.foot_unit.is_some())).map(Phrase::said);
    let phrases = counted.into_iter().chain([words]).chain(unit).chain(constant_facts(model, state).into_iter().map(Phrase::said));
    Foot { scope: Some(Scope::of(phrases)), total: spec.total.clone(), all: None, share: None }
}

fn constant_facts(model: &TableModel, state: &TableState) -> Vec<String> {
    state.choices.visible(model).into_iter().filter(|_| !state.choices.opened).filter_map(|column| {
        let row = model.constant(column)?;
        if model.look(column).kind == Kind::Figure && let [pane] = model.spec().panes.as_ref()
            && pane.title.text().is_some_and(|title| Some(title.as_str()) == model.spec().title.as_deref())
        {
            return None;
        }
        let facts = crate::facts::compose(model, row, column, None);
        let item = *facts.items().first()?;
        if item.value().is_some_and(widget_core::Value::is_zero) {
            return None;
        }
        let label = &*model.columns()[column].label;
        let said = crate::facts::said(item.text()).trim();
        let names_itself = said.split_whitespace().next().zip(label.split_whitespace().next()).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
        (!said.is_empty() && said != crate::facts::NONE).then(|| match model.look(column).kind {
            _ if names_itself => said.to_owned(),
            Kind::Date => format!("{label} {said}"),
            _ => format!("{label}: {said}"),
        })
    }).collect()
}

fn names_cut(model: &TableModel, fit: &Fit, rows: &[usize], cx: &Ctx<'_>) -> bool {
    let st = &cx.styles.table;
    let tree = fit::tree_column(model, fit.cols.iter().map(|c| c.column));
    let treed = fit::treed(model, rows);
    let acting = acts_in(model, fit.cols.iter().map(|c| c.column));
    let width = |s: &str, role: TypeRole| cx.text.width(s, &cx.ty(role));
    fit.cols.iter().enumerate().filter(|(_, c)| matches!(model.look(c.column).kind, Kind::Who | Kind::Text)).any(|(ci, c)| {
        let named = |row: usize| match model.rows.cell(row, c.column) {
            TableCell::Who(w) if w.sub.is_none() && !w.art.as_ref().is_some_and(|a| a.is_flag() || (c.country_who && fit::country_tag(model, row, w).is_some())) => w.name.text().map(|t| (t.as_str(), w.note.as_ref().map(|n| format!(" \u{b7} {}", n.as_str())), w.art.is_some())),
            TableCell::Text(t, note) => t.text().map(|t| (t.as_str(), note.as_ref().map(|n| format!(" {}", n.as_str())), false)),
            _ => None,
        };
        let (a, b) = c.inner();
        rows.iter().any(|&row| {
            let Some((name, note, pictured)) = named(row) else { return false };
            let indent = if Some(ci) == tree && treed { fit::tree_offset(model, row, cx) + st.tree_indent } else { 0.0 };
            let (art_width, _, gap) = c.artwork(model, st);
            let art = if pictured { art_width + gap } else { 0.0 };
            let acts = if acting == Some(c.column) { resting_actions(model, row, fit.buttons_over, cx) } else { 0.0 };
            let role = if model.rows.info(row).total { TypeRole::BodyStrong } else { st.name_font };
            width(name, role) + note.map_or(0.0, |n| width(&n, st.note_font)) > b - a - indent - art - acts
        })
    })
}

fn depth(model: &TableModel, rows: &[usize]) -> usize {
    let store = &model.rows;
    rows.iter().map(|&row| std::iter::successors(store.info(row).parent.as_ref(), |key| store.position(key).and_then(|at| store.info(at).parent.as_ref())).take(store.len()).count()).max().unwrap_or(0)
}

fn with_descendants(model: &TableModel, rows: &[usize]) -> Vec<usize> {
    let store = &model.rows;
    let mut out = rows.to_vec();
    if !rows.iter().any(|&row| store.info(row).branch) {
        return out;
    }
    let shown = order::shown_rows(store, model.hour);
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); store.len()];
    for row in (0..store.len()).filter(|&row| shown.as_ref().is_none_or(|s| s[row])) {
        if let Some(parent) = store.info(row).parent.as_ref().and_then(|key| store.position(key)) {
            children[parent].push(row);
        }
    }
    let mut seen = vec![false; store.len()];
    rows.iter().for_each(|&row| seen[row] = true);
    let mut stack = rows.to_vec();
    while let Some(row) = stack.pop() {
        for &child in &children[row] {
            if !std::mem::replace(&mut seen[child], true) {
                out.push(child);
                stack.push(child);
            }
        }
    }
    out
}

fn counted(model: &TableModel, row: usize) -> bool {
    let store = &model.rows;
    if store.info(row).total || model.heading(row) {
        return false;
    }
    let mut parent = store.info(row).parent.as_ref().and_then(|key| store.position(key));
    let mut depth = 0;
    while let Some(at) = parent.filter(|_| depth < store.len()) {
        if !model.heading(at) {
            return false;
        }
        parent = store.info(at).parent.as_ref().and_then(|key| store.position(key));
        depth += 1;
    }
    true
}

pub fn foot_words(model: &TableModel, rows: usize, sorted: Option<usize>, top: Option<u32>, lowest: bool) -> (widget_core::frame::Phrase, Option<String>) {
    let spec = model.spec();
    let unit = spec.foot_unit.clone().or_else(|| sorted.and_then(|c| head_unit(&model.columns()[c].label, model.look(c).unit.as_deref()).map(Arc::from))).map(|u: Arc<str>| u.to_string());
    if let Some(note) = &spec.end_note {
        return (widget_core::frame::Phrase::said(note.to_string()), unit);
    }
    (counted_words(model, rows, top, lowest), unit)
}

fn counted_words(model: &TableModel, rows: usize, top: Option<u32>, lowest: bool) -> widget_core::frame::Phrase {
    let spec = model.spec();
    let country = crate::choices::country_column(model).is_some();
    let nouns = match &spec.noun {
        Some((one, many)) => (&**one, &**many),
        None if country => widget_core::frame::COUNTRIES,
        None => widget_core::frame::ROWS,
    };
    widget_core::frame::Phrase::Count(widget_core::frame::Count::new(rows, top, nouns, lowest))
}

#[derive(Clone, Debug)]
pub struct TableLayout {
    pub body: Rect,
    pub hour: i32,
    pub order: Ordered,
    pub next_order: Option<Ordered>,
    pub scales: Vec<Option<Scale>>,
    pub next_scales: Vec<Option<Scale>>,
    pub next_shown: Option<Vec<bool>>,
    pub fit: Fit,
    pub fitted_foot: Option<widget_core::frame::Foot>,
    pub measured: Vec<usize>,
    pub fitted: Vec<usize>,
    pub names: fit::Names,
    pub panes: Vec<PaneGeo>,
    pub head: Option<Rect>,
    pub heads: Vec<Head>,
    pub notice: Option<(Rect, ShapedText, String)>,
    pub rows_top: f32,
    pub viewport: f32,
    pub whole: f32,
    pub extent: f32,
    pub scroll: f32,
    pub scroll_x: f32,
    pub max_scroll_x: f32,
    pub placed: Vec<Placed>,
    pub sort: Option<(u16, Direction)>,
    pub nav: Vec<(usize, usize)>,
    pub fresh: Option<(Rect, ShapedText, Stamp)>,
    pub density: Density,
    pub chrome: Stamp,
    pub head_keys: Vec<Arc<str>>,
    pub more: Option<More>,
    pub kept: Vec<Option<(usize, usize, f32)>>,
    pub natural: Natural,
    pub stacked: bool,
    pub top: Option<u32>,
    pub chosen: Option<u32>,
    pub opened: Option<Arc<BTreeMap<RowKey, bool>>>,
}

impl Placed {
    pub(crate) fn row_band(&self, pane: &PaneGeo) -> Rect {
        self.areas.iter().find_map(|(target, rect)| matches!(target, TableTarget::Row(_)).then_some(*rect))
            .unwrap_or_else(|| Rect::new(pane.x, 0.0, pane.x + pane.width, self.height))
    }

    pub fn cells(&self) -> impl Iterator<Item = &Spoken> {
        self.outs.iter().filter_map(|o| o.spoken.as_ref())
    }

}

impl TableLayout {
    pub fn is_open(&self, model: &TableModel, row: usize, open: &BTreeMap<RowKey, bool>) -> bool {
        let info = model.rows.info(row);
        let key = model.rows.key(row);
        let fallback = || self.opened.as_ref().map_or(info.open, |opened| opened.get(key).copied().unwrap_or(info.open));
        info.branch && open.get(key).copied().unwrap_or_else(fallback)
    }

    pub fn titled(&self) -> f32 {
        if self.stacked { self.panes.first().map_or(0.0, |p| p.geo.lead) } else { 0.0 }
    }

    pub fn placed(&self, key: &RowKey) -> Option<&Placed> {
        self.placed.iter().find(|p| &p.key == key)
    }

    pub fn row_rect(&self, nav: usize) -> Rect {
        let line = self.nav.get(nav).map(|&(_, line)| line);
        if let Some(p) = self.placed.iter().find(|p| !p.ghost && Some(p.line) == line) {
            return p.row_band(&self.panes[p.pane]).translate(0.0, self.rows_top + p.top - self.scroll);
        }
        let (top, h) = self.span(nav);
        let y = self.rows_top + top - self.scroll;
        Rect::new(self.body.x0, y, self.body.x1, y + h)
    }

    pub fn rows<'a>(&'a self, model: &'a TableModel) -> TableRows<'a> {
        TableRows { layout: self, model }
    }

    pub fn target(&self, index: usize) -> TableTarget {
        let line = self.nav.get(index).map_or(0, |&(_, l)| l);
        TableTarget::of_line(&self.order.lines[line].id)
    }

    pub fn span(&self, index: usize) -> (f32, f32) {
        let Some(&(pane, line)) = self.nav.get(index) else { return (0.0, 0.0) };
        let p = &self.panes[pane];
        let local = p.local(line).unwrap_or(0);
        (p.geo.top(local), p.geo.height(local))
    }

    pub(crate) fn nav_of(&self, line: usize) -> Option<usize> {
        let mut before = 0;
        for p in self.panes.iter().inspect(visit) {
            if let Some(k) = p.local(line).filter(|&k| k < p.geo.count) {
                return Some(before + k);
            }
            before += p.geo.count;
        }
        None
    }

    fn special(&self, id: &LineId) -> Option<usize> {
        let placed = self.placed.iter().inspect(visit).find(|p| &p.id == id).map(|p| p.line);
        placed.or_else(|| self.order.specials.iter().inspect(visit).map(|&i| i as usize).find(|&i| self.order.lines.get(i).is_some_and(|l| &l.id == id)))
    }
}

fn visit<T>(_: &T) {
}

pub struct TableRows<'a> {
    layout: &'a TableLayout,
    model: &'a TableModel,
}

impl Rows<TableTarget> for TableRows<'_> {
    fn len(&self) -> usize {
        self.layout.nav.len()
    }

    fn target(&self, index: usize) -> TableTarget {
        self.layout.target(index)
    }

    fn position(&self, target: &TableTarget) -> Option<usize> {
        let l = self.layout;
        let line = match target {
            TableTarget::Head(k) | TableTarget::Edge(k) | TableTarget::HeadTool(k, _) => return l.heads.iter().any(|h| l.head_keys.get(h.column) == Some(k)).then_some(0),
            TableTarget::Fresh => return l.fresh.is_some().then_some(0),
            TableTarget::Columns => return l.more.is_some().then_some(0),
            TableTarget::Cell(_, c) if !l.fit.cols.iter().any(|col| l.head_keys.get(col.column) == Some(c)) => return None,
            TableTarget::Row(k) | TableTarget::Cell(k, _) | TableTarget::Toggle(k) | TableTarget::Collect(k) => self.model.rows.position(k).and_then(|r| l.order.line_of(r))?,
            TableTarget::Group { pane, group } => l.special(&LineId::Group { pane: *pane, group: group.clone() })?,
            TableTarget::Gap { pane, first } => l.special(&LineId::Gap { pane: *pane, first: *first })?,
        };
        l.nav_of(line)
    }

    fn span(&self, index: usize) -> (f32, f32) {
        self.layout.span(index)
    }

    fn name(&self, index: usize) -> &str {
        let l = self.layout;
        let Some(&(_, line)) = l.nav.get(index) else { return "" };
        l.order.lines.get(line).and_then(|x| x.name.as_ref()).map_or("", Text::as_str)
    }

    fn viewport(&self) -> f32 {
        self.layout.viewport
    }

    fn extent(&self) -> f32 {
        self.layout.extent
    }

    fn band(&self, y: f32) -> (f32, f32) {
        ruler_band(&self.layout.panes, self.layout.titled(), self.layout.extent, y)
    }
}

fn ruler_band(panes: &[PaneGeo], titled: f32, extent: f32, y: f32) -> (f32, f32) {
    if titled > 0.0 && extent > 0.0 {
        let y = y.clamp(0.0, extent);
        if let Some(p) = panes.iter().find(|p| y < p.geo.extent()).or(panes.last()) {
            let title = p.geo.lead - titled;
            return if y < p.geo.lead { (title, titled) } else { p.geo.band(y, extent) };
        }
    }
    match panes.iter().max_by(|a, b| a.geo.extent().total_cmp(&b.geo.extent())) {
        Some(p) if extent > 0.0 => p.geo.band(y.clamp(0.0, extent), extent),
        _ => (0.0, extent.max(0.0)),
    }
}

fn stack(panes: &mut [PaneGeo], titled: f32) {
    if titled <= 0.0 {
        return;
    }
    let mut top = 0.0;
    for p in panes {
        p.geo.lead = top + titled;
        top = p.geo.extent();
    }
}

fn heads_whole(model: &TableModel, fit: &Fit, sorted: Option<usize>, cx: &Ctx<'_>) -> bool {
    let st = &cx.styles.table;
    let font = cx.ty(st.head_font);
    let headed = |c: &Col| !matches!(model.look(c.column).kind, Kind::Icons | Kind::Mark | Kind::Action) && (c.names || model.look(c.column).kind != Kind::Who);
    fit.content <= fit.room
        && fit.cols.iter().filter(|c| headed(c)).all(|c| {
            let (x0, x1) = c.inner();
            let arrow = if sorted == Some(c.column) { st.sort_arrow_width } else { 0.0 };
            let room = (x1 - x0 - arrow).max(0.0);
            let label = fit::head_label(model, c.column, room, cx);
            cx.text.width(&label, &font) <= room
        })
}

pub fn row_height(model: &TableModel, choices: &Choices, st: &TableStyle) -> f32 {
    let d = choices.density(model);
    if model.spec().media.is_some() { st.media_row_height.get(d) } else { st.row_height.get(d) }
}

fn line_height(model: &TableModel, line: &Line, st: &TableStyle, base: f32) -> f32 {
    match line.kind {
        LineKind::Group(_) => st.group_head_height,
        LineKind::Gap(from, _) if is_marker(model, from) => st.marker_row_height,
        LineKind::Gap(..) => st.gap_row_height,
        LineKind::Row if line.level > 1 && model.rows.info(line.row as usize).parent.is_some() => st.child_row_height,
        LineKind::Row => base,
    }
}

fn subject_heights(model: &TableModel, order: &Ordered, fit: &Fit, base: f32, cx: &Ctx<'_>) -> Vec<f32> {
    let st = &cx.styles.table;
    let mut heights = Vec::new();
    for col in fit.cols.iter().filter(|c| model.look(c.column).subject.is_some()) {
        let (left, right) = col.inner();
        for (i, line) in order.lines.iter().enumerate().filter(|(_, line)| line.is_row()) {
            let TableCell::Text(value, _) = model.rows.cell(line.row as usize, col.column) else { continue };
            let lines = cx.wrap(&crate::facts::text_of(value).drawn, st.name_font, (right - left).max(0.0));
            if lines.len() > 1 {
                if heights.is_empty() {
                    heights = order.lines.iter().map(|line| line_height(model, line, st, base)).collect();
                }
                heights[i] = heights[i].max(base + (lines.len() - 1) as f32 * cx.ty(st.name_font).line_height);
            }
        }
    }
    heights
}

fn says_nothing(model: &TableModel, line: &Line, fit: &Fit) -> bool {
    let row = line.row as usize;
    if !line.is_row() || !model.rows.info(row).total {
        return false;
    }
    let mut figures = fit.cols.iter().filter(|c| !model.look(c.column).kind.text_like()).peekable();
    figures.peek().is_some() && figures.all(|c| model.rows.cell(row, c.column).value().is_some_and(|v| matches!(v, widget_core::Value::NotApplicable(_))))
}

fn live_end(model: &TableModel, lines: &[Line], i: usize) -> bool {
    let live = |l: &Line| l.is_row() && l.level == 1 && model.rows.info(l.row as usize).live;
    live(&lines[i]) && lines[i + 1..].iter().find(|l| l.level <= 1).is_some_and(|n| !live(n))
}

fn geometry(model: &TableModel, o: &Ordered, range: std::ops::Range<usize>, pick: Option<&[u32]>, st: &TableStyle, (full, trim): (f32, f32), feed: &[f32]) -> Geometry {
    let lines = &o.lines[..range.end];
    let base = full - trim;
    let height = |s: usize| widget_core::list::whole(feed.get(s).copied().unwrap_or_else(|| line_height(model, &lines[s], st, full))) - trim;
    let mut list: Vec<(u32, f32)> = match pick {
        None if !feed.is_empty() => range.clone().filter(|&s| (height(s) - base).abs() > f32::EPSILON).map(|s| ((s - range.start) as u32, height(s))).collect(),
        None => o.specials.iter().map(|&s| s as usize).filter(|s| range.contains(s)).map(|s| ((s - range.start) as u32, height(s))).collect(),
        Some(p) => p.iter().enumerate().filter(|(_, s)| !(lines[**s as usize].is_row() && lines[**s as usize].level == 1)).map(|(k, s)| (k as u32, height(*s as usize))).collect(),
    };
    let count = pick.map_or(range.len(), <[u32]>::len);
    if model.spec().log.is_some() && feed.is_empty() {
        for local in 0..count {
            let i = pick.map_or(range.start + local, |p| p[local] as usize);
            if live_end(model, lines, i) {
                let local = local as u32;
                match list.binary_search_by_key(&local, |s| s.0) {
                    Ok(k) => list[k].1 += widget_core::list::whole(st.live_end_gap),
                    Err(k) => list.insert(k, (local, base + widget_core::list::whole(st.live_end_gap))),
                }
            }
        }
    }
    let mut cum = 0.0;
    let specials = list
        .into_iter()
        .map(|(i, h)| {
            let out = (i, h, cum);
            cum += h - base;
            out
        })
        .collect();
    let (lead, trail) = match (model.spec().paged, o.panes.len() <= 1) {
        (Some(paged), true) => (paged.newer as f32 * base, paged.older as f32 * base),
        _ => (0.0, 0.0),
    };
    Geometry { base, specials, count, lead, trail }
}

fn notice(model: &TableModel, order: &Ordered) -> Option<String> {
    let gaps = &model.spec().gaps;
    let unplaced: Vec<&Gap> = order.unplaced.iter().filter_map(|&g| gaps.get(usize::from(g))).collect();
    let (first, last) = unplaced.iter().map(|g| (g.first, g.last.min(model.hour))).reduce(|(a, b), (x, y)| (a.min(x), b.max(y)))?;
    let kind = if unplaced.iter().all(|g| g.kind == Darkness::Load) {
        Darkness::Load
    } else if unplaced.iter().all(|g| g.kind.is_marker()) {
        Darkness::Blind
    } else {
        Darkness::Gap
    };
    Some(format!("{} \u{b7} {}", kind.label(), format_date_range(first, last)))
}

pub(crate) fn run(model: &TableModel, from: u16, through: u16) -> Vec<&Gap> {
    let gaps = &model.spec().gaps;
    let (Some(a), Some(b)) = (gaps.get(usize::from(from)), gaps.get(usize::from(through))) else { return Vec::new() };
    if from == through {
        return vec![a];
    }
    let (lo, hi) = (a.first.min(b.first), a.last.max(b.last));
    let mut run: Vec<&Gap> = gaps.iter().filter(|g| g.kind.is_marker() && g.first >= lo && g.last <= hi).collect();
    run.sort_by_key(|g| (g.first, g.last));
    run
}

pub(crate) fn gap_said(model: &TableModel, from: u16, through: u16) -> Option<(Darkness, String, String)> {
    let run = run(model, from, through);
    let (first, last) = (run.first()?, run.last()?);
    let span = format_date_range(first.first, last.last.min(model.hour));
    let kind = if run.iter().all(|g| g.kind == Darkness::Load) { Darkness::Load } else { first.kind.min_marker() };
    let words = format!("{} \u{b7} {span}", kind.label());
    let spoken = words.clone();
    Some((kind, words, spoken))
}

pub(crate) fn is_marker(model: &TableModel, from: u16) -> bool {
    model.spec().gaps.get(usize::from(from)).is_some_and(|g| g.kind.is_marker())
}

pub(crate) fn marker_marks(words: &str, x0: f32, x1: f32, height: f32, cx: &Ctx<'_>, marks: &mut Vec<(u16, Mark)>) {
    let st = &cx.styles.table;
    let left = x0 + st.row_margin_x + st.cell_pad_x;
    let text = cx.fit_label(words, TypeRole::Label, (x1 - left - st.cell_pad_x).max(0.0));
    let end = left + text.width + st.cell_pad_x;
    marks.push((ROW, Mark::Text { origin: Point::new(left.round(), baseline(0.0, height, &text)), text, ink: cx.ink(st.missing_ink) }));
    let y = f32::midpoint(height, 0.0).round();
    if end < x1 - st.row_margin_x {
        marks.push((ROW, Mark::Rule { rect: Rect::new(end.round(), y, x1 - st.row_margin_x, y + cx.hairline()), role: st.divider }));
    }
}

fn same_frame(a: &TableModel, b: &TableModel) -> bool {
    std::ptr::eq(a, b) || (a.spec == b.spec && order::same_store(&a.rows, &b.rows) && a.columns() == b.columns())
}

fn comparable(model: &TableModel, now: &Ordered, next: &TableModel, then: &Ordered) -> bool {
    match (now.sort, then.sort) {
        (Some((a, da)), Some((b, db))) => {
            let (a, b) = (usize::from(a), usize::from(b));
            da == db && model.columns()[a].key == next.columns()[b].key && model.look(a).kind == next.look(b).kind
        }
        (None, None) => true,
        _ => false,
    }
}

struct Before<'a> {
    model: &'a TableModel,
    next: Option<&'a TableModel>,
    state: &'a TableState,
    body: Rect,
}

struct Was<'a> {
    model: &'a TableModel,
    next: Option<&'a TableModel>,
    scales: Vec<Option<Scale>>,
    next_scales: Vec<Option<Scale>>,
    next_shown: Option<Vec<bool>>,
    pool: Pool,
}

pub(crate) struct Pool {
    placed: Vec<Option<Placed>>,
    cursor: usize,
    index: Option<HashMap<LineId, usize>>,
    pub(crate) probes: usize,
}

impl Pool {
    pub(crate) fn new(placed: Vec<Placed>) -> Self {
        Pool { placed: placed.into_iter().map(Some).collect(), cursor: 0, index: None, probes: 0 }
    }

    pub(crate) fn take(&mut self, pane: usize, id: &LineId) -> Option<Placed> {
        let fits = |p: &Option<Placed>| p.as_ref().is_some_and(|p| p.pane == pane && &p.id == id);
        if self.index.is_none() {
            self.probes += 1;
            if self.placed.get(self.cursor).is_some_and(fits) {
                self.cursor += 1;
                return self.placed[self.cursor - 1].take();
            }
            self.probes += self.placed.len();
            self.index = Some(self.placed.iter().enumerate().filter_map(|(i, p)| p.as_ref().map(|p| (p.id.clone(), i))).collect());
        }
        self.probes += 1;
        let i = *self.index.as_ref()?.get(id)?;
        if fits(&self.placed[i]) { self.placed[i].take() } else { None }
    }
}

fn scaled(model: &TableModel, c: &Col) -> bool {
    c.bars || matches!(model.look(c.column).kind, Kind::Track | Kind::Share | Kind::TwoWay | Kind::Shaded)
}

fn chosen_open(defaults: &BTreeMap<RowKey, bool>, chosen: &BTreeMap<RowKey, bool>) -> BTreeMap<RowKey, bool> {
    defaults.iter().map(|(key, &open)| (key.clone(), chosen.get(key).copied().unwrap_or(open))).collect()
}

pub(crate) fn stacked_subjects(model: &TableModel, cx: &Ctx<'_>) -> bool {
    let subjects = model.spec().looks.iter().filter(|look| look.subject.is_some());
    subjects.clone().any(|look| look.bars) || subjects.count() > cx.styles.table.subject_inline_count as usize
}

pub fn layout(model: &TableModel, next: Option<&TableModel>, state: &TableState, body: Rect, cx: &Ctx<'_>, mut previous: Option<Previous<'_, TableFamily>>) -> TableLayout {
    let st = &cx.styles.table;
    let spec = model.spec();
    let mut names = previous.as_mut().map(|p| std::mem::take(&mut p.layout.names)).unwrap_or_default();
    let (before, mut old) = match previous {
        Some(Previous { model: pm, next: pn, state: ps, body: pb, layout }) if same_frame(pm, model) && ps.choices == state.choices => (Some(Before { model: pm, next: pn, state: ps, body: pb }), Some(layout)),
        _ => (None, None),
    };
    let feed = crate::feed::of(model);
    let shut = BTreeMap::new();
    let page_of = |body: Rect| widget_core::natural::page(&cx.styles.frame, (body.width(), body.height()));
    let page = page_of(body);
    let families = Families::of(model);
    let head_height = if spec.looks.iter().any(|look| look.subject.is_some()) {
        let name = cx.ty(st.subject_name_font).line_height;
        let sub = cx.ty(st.subject_sub_font).line_height + st.subject_gap + st.cell_pad_x;
        if state.choices.opened && !stacked_subjects(model, cx) {
            (st.cell_pad_x + (name + sub).max(st.subject_art_h + st.cell_pad_x)).ceil()
        } else if state.choices.opened {
            let top = st.cell_pad_x + st.subject_art_h.max(st.head_tool_size) + st.subject_gap;
            st.subject_head_height.max((top + name * st.subject_lines_count as f32 + sub).ceil())
        } else {
            (name * st.name_lines_count as f32 + sub).ceil()
        }
    } else if spec.looks.iter().any(|look| look.head.is_some()) {
        st.column_head_height.max((cx.ty(st.head_font).line_height + cx.ty(TypeRole::Label).line_height).ceil())
    } else {
        st.column_head_height
    };
    let whole_fits = |body: Rect| {
        let base = row_height(model, &state.choices, st);
        let rows: f32 = (0..model.len()).map(|r| if model.rows.info(r).parent.is_some() { st.child_row_height } else { base }).sum();
        state.choices.opened && head_height + rows <= body.height()
    };
    let opened = |every: bool| -> BTreeMap<RowKey, bool> {
        let (adds, draws) = (families.adding(model), if every { families.drawing(model) } else { vec![false; model.len()] });
        let folds = (0..model.len()).filter(|&r| matches!(model.rows.info(r).fold, Some(widget_models::table::Fold::More(_)))).map(|r| (model.rows.key(r).clone(), false));
        (0..model.len()).filter(|&r| model.rows.info(r).branch).map(|r| (model.rows.key(r).clone(), spec.log.is_none() && (draws[r] || adds[r]))).chain(folds).collect()
    };
    let defaults = (page || state.choices.opened).then(|| Arc::new(opened(whole_fits(body))));
    let opened_now = defaults.as_ref().map(|defaults| chosen_open(defaults, &state.open));
    let opened_before = before.as_ref().zip(old.as_ref().and_then(|o| o.opened.as_ref())).map(|(b, defaults)| chosen_open(defaults, &b.state.open));
    let expanded: &BTreeMap<RowKey, bool> = if feed.is_some() { &shut } else { opened_now.as_ref().unwrap_or(&state.open) };
    let order = match (&before, old.as_mut()) {
        (Some(b), Some(o)) => order::kept(model, order::wanted(model, &state.sort), expanded, b.model, if feed.is_some() { &shut } else { opened_before.as_ref().unwrap_or(&b.state.open) }, std::mem::take(&mut o.order)),
        _ => order::fresh(model, order::wanted(model, &state.sort), expanded),
    };
    let sort = order.sort;
    let sorted = sort.map(|(c, _)| usize::from(c));
    let pane_count = spec.panes.len().max(1);
    let gutter = if pane_count > 1 { st.pane_gutter } else { 0.0 };
    let side_w = ((body.width() - gutter * (pane_count - 1) as f32) / pane_count as f32).floor().max(1.0);
    let side_w = if feed.is_some() { side_w.min(cx.styles.card.row_max_width) } else { side_w };
    let same_model = before.as_ref().is_some_and(|b| std::ptr::eq(b.model, model));
    let chosen = state.top.or(spec.top);
    let mut top_n = chosen;
    let kept_panes: Vec<(std::ops::Range<usize>, order::Retained)> = (0..pane_count)
        .map(|p| {
            let range = order.panes.get(p).map_or(0..0, |r| r.start as usize..r.end as usize);
            let retained = order::retained(model, &order, range.clone(), top_n);
            (range, retained)
        })
        .collect();
    let mut measured: Vec<usize> = kept_panes
        .iter()
        .flat_map(|(range, r)| -> Box<dyn Iterator<Item = usize> + '_> {
            match &r.pick {
                Some(pick) => Box::new(pick.iter().map(|&l| l as usize)),
                None => Box::new(range.clone()),
            }
        })
        .filter_map(|line| order.lines.get(line).filter(|l| l.is_row()).map(|l| l.row as usize))
        .collect();
    let mut fitted = with_descendants(model, &measured);
    let has_title = !spec.panes.is_empty() && !matches!(spec.panes.as_ref(), [pane] if pane.title.text().is_some_and(|name| Some(name.as_str()) == cx.header_measure));
    let same_title = old.as_ref().is_some_and(|o| o.panes.first().is_some_and(|p| p.title.is_some()) == has_title);
    let reusable = |fitted: &[usize], measured: &[usize]| same_model && same_title && matches!((&before, &old), (Some(b), Some(o)) if b.body.width() == body.width() && o.sort.map(|(c, _)| c) == sort.map(|(c, _)| c) && o.fitted == fitted && (spec.log.is_none() || depth(model, &o.measured) == depth(model, measured)));
    let mut fit_reused = reusable(&fitted, &measured);
    let mut side_fit = None;
    let stacked = match old.as_ref() {
        Some(o) if fit_reused => o.stacked,
        _ if pane_count > 1 && feed.is_none() && (state.choices.opened || (spec.head && spec.narrow == crate::model::NarrowMode::Hide)) => {
            let beside = fit::fit(model, (side_w - cue_room(model, &fitted, cx), 0.0), sorted, (&fitted, if spec.log.is_some() { &measured } else { &fitted }), (&state.choices, &state.forms), &mut names, cx);
            let whole = heads_whole(model, &beside, sorted, cx) && (!state.choices.opened || (beside.hidden.is_empty() && beside.natural <= beside.room));
            side_fit = whole.then_some(beside);
            !whole
        }
        _ => false,
    };
    let (pane_w, gutter) = if stacked { (body.width().floor().max(1.0), 0.0) } else { (side_w, gutter) };

    let noticed = notice(model, &order);
    widget_core::states::withhold(&spec.warnings, Some(model.hour));
    let mut y = body.y0 + crate::summary::height(model, body, cx);
    let notice = noticed.map(|words| {
        let r = Rect::new(body.x0, y, body.x1, y + st.gap_row_height);
        y += st.gap_row_height;
        let room = (body.width() - st.row_margin_x - st.row_margin_x - st.cell_pad_x - st.cell_pad_x).max(0.0);
        (r, cx.fit_whole(&words, st.missing_font, room), words)
    });
    let title_row = (has_title && !stacked).then(|| {
        let r = Rect::new(body.x0, y, body.x1, y + st.pane_title_height);
        y += st.pane_title_height;
        r
    });
    let head = spec.head.then(|| {
        let r = Rect::new(body.x0, y, body.x1, y + head_height);
        y += head_height;
        r
    });
    let rows_top = y;
    let viewport = (body.y1 - rows_top).max(1.0);
    let base = widget_core::list::whole(match feed {
        Some(look) => crate::feed::band_height(look, pane_w, state.choices.density(model), cx),
        None => row_height(model, &state.choices, st),
    });
    let mut heights = crate::feed::heights(model, &order, pane_w, state.choices.density(model), cx);
    let mut panes = Vec::with_capacity(pane_count);
    let ranked = kept_panes.first().map_or(0, |(_, kept)| kept.ranked);
    for (p, (range, order::Retained { pick, ghost, nothing, .. })) in kept_panes.into_iter().enumerate() {
        let geo = geometry(model, &order, range.clone(), pick.as_deref(), st, (base, 0.0), &heights);
        let x = if stacked { body.x0 } else { body.x0 + p as f32 * (pane_w + gutter) };
        panes.push(PaneGeo { index: p, x, width: pane_w, lines: range, pick, geo, ghost, nothing, title: None });
    }
    let titled = if stacked { st.pane_title_height } else { 0.0 };
    stack(&mut panes, titled);
    let extent = panes.iter().map(|p| p.geo.extent()).fold(0.0, f32::max);
    let grows = top_n.is_some() && feed.is_none() && spec.paged.is_none() && matches!(panes.as_slice(), [pane] if pane.ghost.is_some());
    if let (Some(n), [pane]) = (top_n, panes.as_slice())
        && grows
        && extent + base <= viewport
        && widget_core::natural::page(&cx.styles.frame, (body.width(), body.height()))
    {
        let (range, x, width) = (pane.lines.clone(), pane.x, pane.width);
        let mut more = n.saturating_add(((viewport - extent) / base).floor() as u32).min(ranked.max(n));
        while more > n {
            let order::Retained { pick, ghost, nothing, .. } = order::retained(model, &order, range.clone(), Some(more));
            let geo = geometry(model, &order, range.clone(), pick.as_deref(), st, (base, 0.0), &heights);
            if geo.extent() <= viewport {
                panes[0] = PaneGeo { index: 0, x, width, lines: range, pick, geo, ghost, nothing, title: None };
                stack(&mut panes, titled);
                top_n = Some(more);
                let lines: Vec<usize> = panes[0].pick.as_ref().map_or_else(|| panes[0].lines.clone().collect(), |pick| pick.iter().map(|&l| l as usize).collect());
                measured = lines.into_iter().filter_map(|line| order.lines.get(line).filter(|l| l.is_row()).map(|l| l.row as usize)).collect();
                fitted = with_descendants(model, &measured);
                fit_reused = reusable(&fitted, &measured);
                break;
            }
            more -= 1;
        }
    }
    let fit = match (old.as_mut(), side_fit) {
        _ if feed.is_some() => fit::Fit { room: pane_w, natural: pane_w, content: pane_w, ..Default::default() },
        (Some(o), _) if fit_reused => std::mem::take(&mut o.fit),
        (_, Some(beside)) => beside,
        _ => fit::fit(model, (pane_w - cue_room(model, &fitted, cx), if title_row.is_some() { 0.0 } else { more_room(model, &state.choices, cx) }), sorted, (&fitted, if spec.log.is_some() { &measured } else { &fitted }), (&state.choices, &state.forms), &mut names, cx),
    };
    let fit = if feed.is_some() || fit_reused { fit } else { names_beside_flags(model, fit, (&fitted, sorted), cx) };
    let taller = fit.stacked_log || (feed.is_none() && spec.media.is_none() && names_cut(model, &fit, &fitted, cx));
    let base = if taller {
        let two = if fit.stacked_log { st.row_height.get(state.choices.density(model)) + cx.ty(TypeRole::Label).line_height + st.subject_gap } else { st.media_row_height.get(state.choices.density(model)) };
        widget_core::list::whole(two)
    } else {
        base
    };
    if state.choices.opened && feed.is_none() {
        heights = subject_heights(model, &order, &fit, base, cx);
    }
    let mut dropped = false;
    if feed.is_none() {
        for p in &mut panes {
            let blank = |line: usize| says_nothing(model, &order.lines[line], &fit);
            if (0..p.geo.count).any(|local| blank(p.line(local))) {
                p.pick = Some((0..p.geo.count).map(|local| p.line(local)).filter(|&line| !blank(line)).filter_map(|line| u32::try_from(line).ok()).collect());
                dropped = true;
            }
        }
    }
    if taller || dropped || (feed.is_none() && !heights.is_empty()) {
        for p in &mut panes {
            p.geo = geometry(model, &order, p.lines.clone(), p.pick.as_deref(), st, (base, 0.0), &heights);
        }
        stack(&mut panes, titled);
    }
    let tall = rows_top - body.y0 + panes.iter().map(|p| p.geo.extent()).fold(0.0, f32::max);
    let every = (grows && panes.first().is_some_and(|p| p.ghost.is_some())).then(|| tall + ranked.saturating_sub(top_n.unwrap_or(0)) as f32 * base);
    let grows = every.is_some();
    let frame = &cx.styles.frame;
    let rail = if fit.content >= fit.room + 1.0 { (frame.rail_gap + frame.rail_width).ceil() } else { 0.0 };
    let viewport = (viewport - rail).max(1.0);
    let whole = |geo: &Geometry| geo.extent() <= viewport + geo.count as f32 * frame.row_tighten;
    if let (Some(n), [pane]) = (top_n, panes.as_slice())
        && feed.is_none()
        && spec.paged.is_none()
        && n > 1
        && !whole(&pane.geo)
    {
        let (range, x, width) = (pane.lines.clone(), pane.x, pane.width);
        let mut less = n - 1;
        loop {
            let order::Retained { pick, ghost, nothing, .. } = order::retained(model, &order, range.clone(), Some(less));
            let geo = geometry(model, &order, range.clone(), pick.as_deref(), st, (base, 0.0), &heights);
            if whole(&geo) || less == 1 {
                panes[0] = PaneGeo { index: 0, x, width, lines: range, pick, geo, ghost, nothing, title: None };
                stack(&mut panes, titled);
                top_n = Some(less);
                let lines: Vec<usize> = panes[0].pick.as_ref().map_or_else(|| panes[0].lines.clone().collect(), |pick| pick.iter().map(|&l| l as usize).collect());
                measured = lines.into_iter().filter_map(|line| order.lines.get(line).filter(|l| l.is_row()).map(|l| l.row as usize)).collect();
                break;
            }
            less -= 1;
        }
    }
    let extent = panes.iter().map(|p| p.geo.extent()).fold(0.0, f32::max);
    let trim = if feed.is_some() { 0.0 } else { widget_core::Track::new(extent, viewport, |y| ruler_band(&panes, titled, extent, y)).tighten(0.0, frame.row_tighten) };
    if trim != 0.0 {
        for p in &mut panes {
            p.geo = geometry(model, &order, p.lines.clone(), p.pick.as_deref(), st, (base, trim), &heights);
        }
        stack(&mut panes, titled);
    }
    let base = base - trim;
    let extent = panes.iter().map(|p| p.geo.extent()).fold(0.0, f32::max);
    let at = state.list.scroll.at();
    let held = spec.log.and(state.anchor.as_ref()).filter(|a| a.scroll == at && at > 0.0).and_then(|a| {
        let line = order.position(&LineId::Row(a.key.clone()))?;
        panes.iter().find_map(|p| p.local(line).map(|i| p.geo.top(i))).map(|top| at + (top - a.top))
    });
    let (scroll, whole) = {
        let track = widget_core::Track::new(extent, viewport, |y| ruler_band(&panes, titled, extent, y));
        let scroll = track.clamp(held.unwrap_or(at));
        (scroll, if feed.is_some() { viewport } else { track.window(scroll) })
    };

    let line_of = |key: &RowKey| model.rows.position(key).and_then(|r| order.line_of(r));
    let followed = spec.followed.as_ref().and_then(line_of);
    let focused = state.list.focus.as_ref().filter(|_| state.list.keyboard).and_then(TableTarget::row).and_then(line_of);
    let kept: Vec<Option<(usize, usize, f32)>> = panes
        .iter()
        .map(|p| {
            let f = followed.and_then(|line| p.local(line)).filter(|&f| f < p.geo.count)?;
            let first = p.geo.first_below(scroll);
            let end = first + (first..p.geo.count).take_while(|&i| p.geo.top(i) < scroll + whole).count();
            let covered = widget_core::list::kept_in_sight(f, p.geo.height(f), first..end, |i| (p.geo.top(i), p.geo.height(i)), (scroll, whole));
            covered.filter(|&(at, _)| focused != Some(p.line(at))).map(|(at, top)| (at, f, top))
        })
        .collect();
    let fitted_foot = match old.as_mut() {
        Some(o) if fit_reused && o.measured == measured && o.top == top_n && o.chosen == chosen && o.sort == sort => o.fitted_foot.take(),
        _ => fitted_foot(model, state, top_n, &fit, cx),
    };
    let fit_kept = fit_reused || old.as_ref().is_some_and(|o| o.fit == fit);
    let across = if stacked && !state.choices.opened { 1 } else { pane_count };
    let natural = match feed {
        Some(_) => Natural::size(cx.styles.card.row_max_width, tall),
        None => Natural::size((fit.natural + cue_room(model, &fitted, cx)) * across as f32 + st.pane_gutter * (across - 1) as f32, tall + rail)
            .growing(grows)
            .every(every.map(|every| every + rail))
            .stretching(state.choices.opened && across == 1 && fit.cols.iter().any(|c| (c.bars || crate::fit::progress(model, c.column)) && !c.set)),
    };
    let max_scroll_x = Some(fit.content - fit.room).filter(|over| *over >= 1.0).unwrap_or(0.0);
    let scroll_x = state.scroll_x.clamp(0.0, max_scroll_x);
    let same_place = |o: &TableLayout| o.scroll_x == scroll_x && o.sort.map(|(c, _)| c) == sorted.and_then(|c| u16::try_from(c).ok());
    let chrome_kept = fit_kept && same_title && matches!((&before, &old), (Some(b), Some(o)) if b.body == body && o.sort == sort && same_place(o) && o.notice.as_ref().map(|n| &n.2) == notice.as_ref().map(|n| &n.2));
    let carry = fit_kept && old.as_ref().is_some_and(|o| same_place(o));

    let hidden = fit.hidden.len();
    let chip_row = if hidden > 0 && spec.head && !fit.more_folded { title_row.or(head) } else { None };
    let kept_chrome = match old.as_mut() {
        Some(o) if chrome_kept => {
            let titles: Vec<_> = o.panes.iter_mut().map(|p| p.title.take()).collect();
            Some((std::mem::take(&mut o.heads), titles, o.chrome))
        }
        _ => None,
    };
    let (heads, chrome) = match kept_chrome {
        Some((heads, titles, chrome)) => {
            for (p, t) in panes.iter_mut().zip(titles) {
                p.title = t;
            }
            (heads, chrome)
        }
        None => {
            let last = panes.len().saturating_sub(1);
            let room = |index: usize| pane_w - if chip_row.is_some() && title_row.is_some() && index == last { chip_room(hidden, cx) } else { 0.0 };
            let titles: Vec<(String, f32)> = panes
                .iter()
                .filter_map(|p| model.spec().panes.get(p.index).filter(|pane| pane.art.as_ref().is_some_and(Art::is_flag)).map(|pane| (cells::name_of(&pane.title).drawn, room(p.index) - cx.styles.table.flag_w - cx.styles.table.flag_gap)))
                .collect();
            let names = cx.flag_set(titles.iter().map(|(t, r)| (t.as_str(), *r)), TypeRole::BodyStrong);
            for p in panes.iter_mut().filter(|_| has_title) {
                p.title = pane_title(model, p.index, room(p.index), names, cx);
            }
            let mut heads = Vec::new();
            if let Some(h) = head {
                for p in panes.iter().take(if stacked { 1 } else { panes.len() }) {
                    for c in &fit.cols {
                        let origin = if c.pinned { p.x } else { p.x - scroll_x };
                        let mut cell = head_cell(model, c, origin, h, sort, state.choices.opened, cx);
                        let left = if c.pinned { p.x } else { p.x + fit.pinned_w };
                        let visible = |x: f32, width: f32| x >= left && x + width <= p.x + fit.room;
                        cell.whole &= visible(cell.x, cell.text.width) && cell.subject_prefix.iter().all(|line| visible(cell.x, line.width));
                        heads.push(cell);
                    }
                }
            }
            (heads, Stamp::fresh())
        }
    };
    let more = chip_row.zip(panes.last()).map(|(row, pane)| more(&fit, row, pane, cx));
    let heads = match more.as_ref().filter(|_| title_row.is_none()) {
        Some(m) => heads.into_iter().map(|h| cue_clear_of(h, m.rect, cx)).collect(),
        None => heads,
    };
    let fresh = (spec.log.is_some() && scroll > 0.0)
        .then(|| state.anchor.as_ref().and_then(|a| a.newest))
        .flatten()
        .filter(|&seen| newest(model).is_some_and(|now| now > seen))
        .map(|_| {
            let text = cx.shape(FRESH, TypeRole::Label, None);
            let (w, h) = (text.width + st.action_pad_x + st.action_pad_x, st.action_height);
            let x = (f32::midpoint(body.x0, body.x1) - f32::midpoint(w, 0.0)).round();
            let rect = Rect::from_size(x, rows_top + st.bar_gap, w, h);
            let stamp = old.as_ref().and_then(|o| o.fresh.as_ref()).filter(|(was, ..)| *was == rect).map_or_else(Stamp::fresh, |&(.., stamp)| stamp);
            (rect, text, stamp)
        });
    let mut nav = old.as_mut().map(|o| std::mem::take(&mut o.nav)).unwrap_or_default();
    nav.clear();
    for p in &panes {
        nav.extend((0..p.geo.count).map(|k| (p.index, p.line(k))));
    }

    let next_order = match next.filter(|_| fit.markers) {
        Some(n) => Some(match (&before, old.as_mut().and_then(|o| o.next_order.take())) {
            (Some(Before { next: Some(pn), state: ps, .. }), Some(no)) if same_frame(pn, n) => order::kept(n, order::wanted(n, &state.sort), &state.open, pn, &ps.open, no),
            _ => order::fresh(n, order::wanted(n, &state.sort), &state.open),
        })
        .filter(|no| comparable(model, &order, n, no)),
        None => None,
    };
    let wanted: Vec<usize> = fit.cols.iter().filter(|c| scaled(model, c)).map(|c| c.column).collect();
    let unchanged = |a: Option<&TableModel>, b: Option<&TableModel>| match (a, b) {
        (Some(a), Some(b)) => std::ptr::eq(a, b),
        (None, None) => true,
        _ => false,
    };
    let same_inputs = fit_kept && before.as_ref().is_some_and(|b| std::ptr::eq(b.model, model) && unchanged(b.next, next));
    let next_shown = next.and_then(|n| order::shown_rows(&n.rows, n.hour));
    let (scales, next_scales) = match old.as_ref() {
        Some(o) if same_inputs => (o.scales.clone(), o.next_scales.clone()),
        _ => {
            let mut scales = vec![None; model.columns().len()];
            let mut next_scales = vec![None; model.columns().len()];
            let shown = order.revealing.then(|| order::revealed(&model.rows, model.hour));
            for (&c, s) in wanted.iter().zip(order::scales(model, &wanted, shown.as_deref())) {
                scales[c] = Some(s);
            }
            if let Some(n) = next {
                let mapped: Vec<(usize, usize)> = wanted.iter().filter_map(|&c| next_column(model, n, c).map(|nc| (c, nc))).collect();
                let columns: Vec<usize> = mapped.iter().map(|&(_, nc)| nc).collect();
                for (&(c, _), s) in mapped.iter().zip(order::scales(n, &columns, next_shown.as_deref())) {
                    next_scales[c] = Some(s);
                }
            }
            (scales, next_scales)
        }
    };

    let mut was = match (before, old) {
        (Some(b), Some(o)) if carry => Some(Was { model: b.model, next: b.next, scales: o.scales, next_scales: o.next_scales, next_shown: o.next_shown, pool: Pool::new(o.placed) }),
        _ => None,
    };
    let series = series_of(model, cx);
    let mut g = Step {
        first_visible: 0,
        model,
        series: &series,
        next,
        next_order: next_order.as_ref(),
        order: &order,
        fit: &fit,
        state,
        sorted,
        scroll_x,
        scales: &scales,
        next_scales: &next_scales,
        next_shown: next_shown.as_deref(),
        tree: fit::tree_column(model, fit.cols.iter().map(|c| c.column)),
        treed: fit::treed(model, &fitted),
        acting: acts_in(model, fit.cols.iter().map(|c| c.column)).and_then(|a| fit.cols.iter().position(|c| c.column == a)),
        cued: any_acts(model, &fitted, cx),
        opened: opened_now.as_ref(),
        families: &families,
        cx,
    };
    let mut placed = Vec::new();
    let overscan = st.overscan_rows_count as usize;
    for (p, &kept) in panes.iter().zip(&kept) {
        let visible = p.geo.first_below(scroll);
        g.first_visible = if visible < p.geo.count { p.line(visible) } else { p.lines.end };
        let first = visible.saturating_sub(overscan);
        let mut i = first;
        let mut after = 0usize;
        while i < p.geo.count {
            let top = p.geo.top(i);
            if top >= scroll + whole {
                after += 1;
                if after > overscan {
                    break;
                }
            }
            match kept {
                Some((at, f, kept_top)) if at == i => {
                    let mut row = Placed { held: true, ..place_line(&g, was.as_mut(), p, p.line(f), kept_top, p.geo.height(f), false) };
                    row.marks.retain(|(tag, _)| *tag != GAP);
                    if f != at {
                        let (rect, role) = widget_core::paint::rank_gap((p.x, p.x + p.width), p.geo.height(f), f < at, cx);
                        row.marks.push((GAP, Mark::Rule { rect, role }));
                    }
                    placed.push(row);
                }
                Some((_, f, _)) if f == i => {}
                _ => {
                    let mut row = place_line(&g, was.as_mut(), p, p.line(i), top, p.geo.height(i), false);
                    row.marks.retain(|(tag, _)| *tag != GAP);
                    placed.push(row);
                }
            }
            i += 1;
        }
        if let Some(gl) = p.ghost {
            let top = p.geo.extent();
            if top < scroll + whole + base {
                placed.push(place_line(&g, was.as_mut(), p, gl, top, base, true));
            }
        }
    }

    TableLayout {
        body,
        hour: model.hour,
        order,
        next_order,
        scales,
        next_scales,
        next_shown,
        fit,
        fitted_foot,
        measured,
        fitted,
        names,
        panes,
        head,
        heads,
        notice,
        rows_top,
        viewport,
        whole,
        extent,
        scroll,
        scroll_x,
        max_scroll_x,
        placed,
        sort,
        nav,
        fresh,
        density: state.choices.density(model),
        chrome,
        head_keys: model.columns().iter().map(|c| c.key.clone()).collect(),
        more,
        kept,
        natural,
        stacked,
        top: top_n,
        chosen,
        opened: defaults,
    }
}

pub(crate) fn titles_top(l: &TableLayout) -> f32 {
    let st_h = l.head.map_or(0.0, |h| h.height());
    l.rows_top - st_h
}

fn unit_in_label(label: &str, unit: &str) -> bool {
    let label = label.to_ascii_lowercase();
    let unit = unit.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = label[from..].find(&unit) {
        let start = from + at;
        let end = start + unit.len();
        let before_ok = label[..start].chars().next_back().is_none_or(|c| !c.is_ascii_alphanumeric());
        let after_ok = label[end..].chars().next().is_none_or(|c| !c.is_ascii_alphanumeric());
        if before_ok && after_ok {
            return true;
        }
        from = start + label[start..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

pub(crate) fn head_unit<'a>(label: &str, unit: Option<&'a str>) -> Option<&'a str> {
    let u = unit?.trim();
    if u.is_empty() || unit_in_label(label, u) { None } else { Some(u) }
}

fn head_tools(model: &TableModel, column: usize, rect: Rect, expanded: bool, cx: &Ctx<'_>) -> Vec<(HeadTool, Rect)> {
    if model.spec().picks.is_none() || model.look(column).subject.is_none() {
        return Vec::new();
    }
    let st = &cx.styles.table;
    let tools: &[HeadTool] = if (0..column).any(|c| model.look(c).subject.is_some()) {
        &[HeadTool::Baseline, HeadTool::Remove]
    } else {
        &[HeadTool::Remove]
    };
    let inset = f32::midpoint(st.cell_pad_x, 0.0);
    let count = tools.len() as f32;
    let height = if expanded { st.head_tool_size } else { cx.ty(st.subject_name_font).line_height.min(st.head_tool_size) };
    let size = height.min(((rect.width() - st.cell_pad_x + st.action_gap) / count - st.action_gap).floor().max(0.0));
    let top = if expanded { rect.y0 + inset } else { rect.y0 };
    let start = rect.x1 - inset - count * (size + st.action_gap) + st.action_gap;
    tools.iter().enumerate().map(|(i, &tool)| {
        let x = start + i as f32 * (size + st.action_gap);
        (tool, Rect::from_size(x.round(), top.round(), size, size))
    }).collect()
}

fn subject_name(mut label: &str, room: f32, beside: f32, expanded: bool, cx: &Ctx<'_>) -> (Vec<ShapedText>, ShapedText) {
    let st = &cx.styles.table;
    let font = st.subject_name_font;
    let count = if expanded { st.subject_lines_count } else { st.name_lines_count };
    let mut prefix = Vec::new();
    for _ in 1..count {
        if let Some(line) = cx.fit_entire(label, font, room) {
            return (prefix, line);
        }
        let split = label.match_indices(char::is_whitespace)
            .map_while(|(i, _)| cx.fit_entire(&label[..i], font, beside).map(|line| (i, line)))
            .last();
        let Some((i, line)) = split else { break };
        prefix.push(line);
        label = label[i..].trim_start();
    }
    let width = if !expanded && count == 1 { beside } else { room };
    (prefix, cx.fit_label(label, font, width))
}

fn head_cell(model: &TableModel, c: &Col, origin: f32, h: Rect, sort: Option<(u16, Direction)>, expanded: bool, cx: &Ctx<'_>) -> Head {
    let st = &cx.styles.table;
    let look = model.look(c.column);
    let col = &model.columns()[c.column];
    let rect = Rect::from_size(origin + c.x, h.y0, c.width, h.height());
    let tools = head_tools(model, c.column, rect, expanded, cx);
    let (x0, x1) = c.inner();
    let (x0, x1) = (origin + x0, origin + x1);
    let sorted = sort.filter(|(s, _)| usize::from(*s) == c.column).map(|(_, d)| d);
    let sortable = order::sortable(model.spec(), c.column);
    let arrow = if sortable { st.sort_arrow_width } else { 0.0 };
    for reason in look.missing.iter().chain(&look.partial) {
        widget_core::missing::met_as(&col.label, reason.as_str(), None, Some(model.hour));
    }
    if let Some(crate::model::HeadGroup::Parts(parts)) = &look.head {
        for (part, reason) in parts.iter().filter_map(|p| Some((p, p.missing.as_ref()?))) {
            widget_core::missing::met_as(&part.label, reason.as_str(), None, Some(model.hour));
        }
    }
    let first = if look.kind.text_like() { Direction::Ascending } else { Direction::Descending };
    let room = (x1 - x0 - if sorted.is_some() { arrow } else { 0.0 }).max(0.0);
    let full = head_unit(&col.label, look.unit.as_deref()).map_or_else(|| col.label.to_string(), |unit| format!("{} ({unit})", col.label));
    let mut inline_art = None;
    let (x, subject_prefix, text, whole) = if let Some(subject) = &look.subject {
        let x = rect.x0 + st.cell_pad_x;
        let room = (rect.x1 - st.cell_pad_x - x).max(0.0);
        let beside = tools.first().map_or(room, |(_, tool)| (tool.x0 - st.action_gap - x).clamp(0.0, room));
        let (x, room) = if expanded && !stacked_subjects(model, cx) && let Some(art) = &subject.art {
            let (name, sub) = fit::subject_widths(&col.label, subject, cx);
            let available = (beside - name.max(st.slim_width)).min(room - sub) - st.flag_gap;
            let width = available.floor().min(st.subject_art_w);
            if width >= st.subject_art_h {
                let height = rect.height() - st.cell_pad_x - st.cell_pad_x;
                inline_art = Some((Rect::from_size(x.round(), (rect.y0 + st.cell_pad_x).round(), width, height), art.clone()));
                (x + width + st.flag_gap, beside - width - st.flag_gap)
            } else {
                (x, beside)
            }
        } else {
            (x, room)
        };
        let (prefix, text) = subject_name(&col.label, room, beside, expanded, cx);
        (x, prefix, text, *col.label == *full)
    } else {
        let drawn = crate::fit::head_label(model, c.column, room, cx);
        (x0, Vec::new(), cx.fit_whole(&drawn, st.head_font, room), *drawn == *full)
    };
    let ink = if sorted.is_some() { cx.ink(st.primary_ink) } else { cx.ink(st.tertiary_ink) };
    let edge = st.icon_size.min(h.height());
    let icon = look.icon.as_ref()
        .filter(|art| look.kind == Kind::Figure && whole && !text.truncated && !widget_core::art::missing(art, cx))
        .filter(|_| edge + st.icon_gap + text.width + arrow <= x1 - x)
        .map(|art| (Rect::from_size(x.round(), (h.y0 + f32::midpoint(h.height(), -edge)).round(), edge, edge), art.clone()));
    let x = icon.as_ref().map_or(x, |(rect, _)| rect.x1 + st.icon_gap);
    let icon = inline_art.or(icon);
    let block = x - x0 + text.width;
    let cue = (sortable && sorted.is_none() && !text.glyphs.is_empty() && block + arrow <= x1 - x0).then_some(first);
    let arrow_x = (x0 + block + f32::midpoint(arrow, 0.0)).round();
    let mut parts = Vec::new();
    if let Some(group) = &look.head {
        let labels: Vec<String> = match group {
            crate::model::HeadGroup::Pair(a, b) => vec![a.to_string(), b.to_string()],
            crate::model::HeadGroup::ShortOver => vec!["Short".to_owned(), "Over".to_owned()],
            crate::model::HeadGroup::Parts(p) => p.iter().map(|p| match &p.operator {
                Some(op) => format!("{op} {}", p.label),
                None => p.label.to_string(),
            }).collect(),
        };
        let n = labels.len().max(1) as f32;
        let gap = if matches!(group, crate::model::HeadGroup::Pair(..) | crate::model::HeadGroup::ShortOver) { st.bar_gap } else { 0.0 };
        let slot = (x1 - x0 + gap) / n;
        for (k, l) in labels.into_iter().enumerate() {
            let t = cx.fit_whole(&l, TypeRole::Micro, (slot - gap).max(0.0));
            let left = x0 + slot * k as f32;
            parts.push((left.round(), t));
        }
    }
    let whole = whole && !text.truncated && !text.glyphs.is_empty();
    Head { column: c.column, rect, icon, text, x: x.round(), arrow_x, ink, sorted, sortable, cue, parts, subject_prefix, tools, scrolled: !c.pinned, whole }
}

pub const FRESH: &str = "New Events";

pub fn opens(model: &TableModel, row: usize, cx: &Ctx<'_>) -> bool {
    model.rows.info(row).detail.as_ref().is_some_and(|d| cx.offers(&d.detail))
}

pub(crate) fn row_acts(model: &TableModel, row: usize, cx: &Ctx<'_>) -> bool {
    opens(model, row, cx) || model.row_drill(row).is_some()
}

fn any_acts(model: &TableModel, rows: &[usize], cx: &Ctx<'_>) -> bool {
    rows.iter().any(|&row| row_acts(model, row, cx))
}

pub(crate) fn cue_room(model: &TableModel, rows: &[usize], cx: &Ctx<'_>) -> f32 {
    let slotted = acts_in(model, 0..model.columns().len()).is_some();
    if !slotted && any_acts(model, rows, cx) { widget_core::paint::drill_cue_width(cx) } else { 0.0 }
}

pub fn action_width(cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    st.glyph_size + st.cell_pad_x + st.cell_pad_x
}

fn names_beside_flags(model: &TableModel, fit: Fit, (drawn, sorted): (&[usize], Option<usize>), cx: &Ctx<'_>) -> Fit {
    let mut out = named_beside_flags(model, fit, drawn, cx);
    let acting = acts_in(model, out.cols.iter().map(|c| c.column));
    let mut shift = 0.0;
    for c in &mut out.cols {
        c.x -= shift;
        let kind = model.look(c.column).kind;
        if c.names || c.set || !matches!(kind, Kind::Who | Kind::Flags) || !flagged_column(model, c.column, drawn) {
            continue;
        }
        let acts = if acting == Some(c.column) { actions_room(model, drawn, cx) } else { 0.0 };
        let alone = fit::flags_alone(model, c.column, sorted, acts, cx).ceil();
        let less = (c.width - alone).max(0.0);
        c.width -= less;
        shift += less;
        if c.pinned {
            out.pinned_w -= less;
        }
    }
    out.content -= shift;
    out
}

pub(crate) fn flagged_column(model: &TableModel, column: usize, drawn: &[usize]) -> bool {
    if model.illustrated(column) {
        return false;
    }
    let flag = |row: usize| match model.rows.cell(row, column) {
        TableCell::Who(w) => w.art.as_ref().map(|a| a.is_flag() || model.rows.info(row).country.as_deref() == Some(&*a.short)),
        TableCell::Flags(_) => Some(true),
        _ => None,
    };
    let mut seen = drawn.iter().filter_map(|&row| flag(row)).peekable();
    seen.peek().is_some() && seen.all(|f| f)
}

fn named_beside_flags(model: &TableModel, mut fit: Fit, drawn: &[usize], cx: &Ctx<'_>) -> Fit {
    let over = fit.buttons_over;
    let st = &cx.styles.table;
    let tree = fit::tree_column(model, fit.cols.iter().map(|c| c.column));
    let treed = fit::treed(model, drawn);
    let acting = acts_in(model, fit.cols.iter().map(|c| c.column));
    for (ci, c) in fit.cols.iter_mut().enumerate() {
        let kind = model.look(c.column).kind;
        if !matches!(kind, Kind::Who | Kind::Flags) || !c.names || model.illustrated(c.column) {
            continue;
        }
        let (a, b) = c.inner();
        if kind == Kind::Flags {
            let alone: Vec<(usize, &str)> = drawn
                .iter()
                .filter_map(|&row| match model.rows.cell(row, c.column) {
                    TableCell::Flags(crate::model::FlagList::Listed(items, _)) if items.len() == 1 => items[0].name.text().map(|t| (row, t.as_str())),
                    _ => None,
                })
                .collect();
            let ends = widget_core::ctx::unique_ends(alone.iter().map(|&(_, name)| name));
            let room = b - a - st.flag_w - st.flag_gap;
            c.names = cx.names && (alone.is_empty() || alone.iter().zip(&ends).any(|(&(_, name), &end)| cx.least_width(name, end, st.name_font) <= room));
            c.least = std::sync::Arc::new(alone.iter().zip(ends).map(|(&(row, _), end)| (row, end)).collect());
            continue;
        }
        let flagged: Vec<(usize, String, TypeRole, f32)> = drawn
            .iter()
            .filter_map(|&row| {
                let TableCell::Who(w) = model.rows.cell(row, c.column) else { return None };
                let tag = c.country_who.then(|| fit::country_tag(model, row, w)).flatten();
                w.art.as_ref().filter(|a| a.is_flag() || tag.is_some())?;
                let info = model.rows.info(row);
                let indent = if Some(ci) == tree && treed { fit::tree_offset(model, row, cx) + st.tree_indent } else { 0.0 };
                let (art_w, _, gap) = c.artwork(model, st);
                let acts = if acting == Some(c.column) { resting_actions(model, row, over, cx) } else { 0.0 };
                let facts = crate::facts::compose(model, row, c.column, None);
                let named = widget_core::format::name_or_tag(facts.item(Field::Value)?.text().clone(), tag);
                let strong = info.total || model.rows.cell(row, c.column).figure().is_some_and(|f| f.strong);
                let role = if strong { TypeRole::BodyStrong } else { st.name_font };
                Some((row, named.drawn, role, b - a - indent - art_w - gap - acts))
            })
            .collect();
        let ends = widget_core::ctx::unique_ends(flagged.iter().map(|(_, name, ..)| name.as_str()));
        let some = flagged.iter().zip(&ends).any(|((_, name, role, room), &end)| cx.names && cx.least_width(name, end, *role) <= *room);
        c.least = std::sync::Arc::new(flagged.iter().zip(ends).map(|((row, ..), end)| (*row, end)).collect());
        c.names = some || (flagged.is_empty() && cx.names);
    }
    fit
}

pub fn actions_width(model: &TableModel, row: usize, cx: &Ctx<'_>) -> f32 {
    let buttons = if model.rows.info(row).collect.is_some() { action_width(cx) } else { 0.0 };
    if row_acts(model, row, cx) { buttons.max(widget_core::paint::drill_cue_width(cx)) } else { buttons }
}

fn resting_actions(model: &TableModel, row: usize, over: bool, cx: &Ctx<'_>) -> f32 {
    match over {
        true if row_acts(model, row, cx) => widget_core::paint::drill_cue_width(cx),
        true => 0.0,
        false => actions_width(model, row, cx),
    }
}

pub(crate) fn cues_room(model: &TableModel, rows: &[usize], cx: &Ctx<'_>) -> f32 {
    rows.iter().any(|&row| row_acts(model, row, cx)).then(|| widget_core::paint::drill_cue_width(cx)).unwrap_or(0.0)
}

pub(crate) fn actions_room(model: &TableModel, rows: &[usize], cx: &Ctx<'_>) -> f32 {
    let buttons = if rows.iter().any(|&row| model.rows.info(row).collect.is_some()) { action_width(cx) } else { 0.0 };
    if any_acts(model, rows, cx) { buttons.max(widget_core::paint::drill_cue_width(cx)) } else { buttons }
}

pub(crate) fn acts_in(model: &TableModel, columns: impl IntoIterator<Item = usize>) -> Option<usize> {
    columns.into_iter().find(|&c| matches!(model.look(c).kind, Kind::Who | Kind::Text))
}

fn actions_end(g: &Step<'_, '_>, x0: f32) -> Option<(f32, bool)> {
    if g.fit.stacked_log {
        return Some((x0 + g.fit.content - g.scroll_x, false));
    }
    let c = g.fit.cols.get(g.acting?)?;
    let shift = if c.pinned { 0.0 } else { g.scroll_x };
    Some((x0 + c.inner().1 + c.pad - shift, c.pinned))
}

fn collect_marks(key: &RowKey, end: f32, height: f32, collect: bool, (hot, pointed): (bool, Option<&TableTarget>), cx: &Ctx<'_>, marks: &mut Vec<(u16, Mark)>, areas: &mut Vec<(TableTarget, Rect)>) -> Rect {
    let st = &cx.styles.table;
    let w = action_width(cx);
    let s = st.glyph_size;
    let target = TableTarget::Collect(key.clone());
    let room = Rect::new(end - w, 0.0, end, height);
    let glyph = Rect::from_size((room.x0 + f32::midpoint(w, -s)).round(), f32::midpoint(height, -s).round(), s, s);
    if hot || collect {
        let (icon, ink) = if collect { (widget_core::icons::Icon::Check, cx.ink(st.accent_ink)) } else { (widget_core::icons::Icon::Plus, cx.ink(if hot { st.primary_ink } else { st.tertiary_ink })) };
        let ink = if pointed == Some(&target) {
            let plate = st.action_height.min(height);
            marks.push((ROW, Mark::Fill { rect: Tween::from(Rect::from_size(room.x0, f32::midpoint(height, -plate).round(), w, plate)), colour: cx.ink(st.control_hover_band), radius: cx.radius(scene_style::RadiusRole::Control), is_bar: false }));
            cx.ink(st.primary_ink)
        } else {
            ink
        };
        marks.push((ROW, Mark::Icon { rect: glyph, icon, ink }));
    }
    areas.push((target, room));
    room
}

fn band_marks(g: &Step<'_, '_>, x0: f32, height: f32, names: &[Arc<str>], p: &mut Placed) {
    let cx = g.cx;
    let st = &cx.styles.table;
    let figures: Vec<&Col> = g.fit.cols.iter().filter(|c| g.model.look(c.column).kind != Kind::Who).collect();
    let (Some(first), Some(last)) = (figures.first(), figures.last()) else { return };
    let inset = cx.hairline() + cx.hairline();
    let band = Rect::new(x0 + first.x + st.cell_pad_x - g.scroll_x, inset, x0 + last.x + last.width - st.cell_pad_x - g.scroll_x, height - inset);
    p.scrolled.push((ROW, Mark::Hatch { rect: band }));
    let room = (band.width() - st.cell_pad_x - st.cell_pad_x).max(0.0);
    let listed: Vec<&str> = names.iter().map(|name| &**name).filter(|n| !n.is_empty()).collect();
    let said = |k: usize| {
        let more = (k < listed.len()).then(|| format!("{} More", widget_core::frame::count_words(listed.len() - k)));
        std::iter::once(widget_core::missing::BLANK_VALUE).chain(listed[..k].iter().copied()).chain(more.as_deref()).collect::<Vec<_>>().join(" \u{b7} ")
    };
    let style = cx.ty(st.missing_font);
    let fits = |k: usize| cx.text.width(&said(k), &style) <= room;
    let k = if fits(listed.len()) { listed.len() } else { (0..listed.len()).collect::<Vec<_>>().partition_point(|&k| fits(k)).saturating_sub(1) };
    let text = cx.fit_entire(&said(k), st.missing_font, room).unwrap_or_else(|| cx.fit_whole(widget_core::missing::BLANK_VALUE, st.missing_font, room));
    p.scrolled.push((ROW, Mark::Text { origin: Point::new((band.x0 + st.cell_pad_x).round(), baseline(0.0, height, &text)), text, ink: cx.ink(st.missing_ink) }));
}

pub const ROW: u16 = u16::MAX;
pub const CELL: u16 = u16::MAX - 1;
pub const GAP: u16 = CELL - 1;
pub const RANK: u16 = GAP - 1;

pub(crate) fn next_column(model: &TableModel, next: &TableModel, column: usize) -> Option<usize> {
    let kind = model.look(column).kind;
    next.column(&model.columns()[column].key).filter(|&n| next.look(n).kind == kind)
}

struct Step<'a, 'b> {
    first_visible: usize,
    model: &'a TableModel,
    series: &'a Dealt<RowKey>,
    next: Option<&'a TableModel>,
    next_order: Option<&'a Ordered>,
    order: &'a Ordered,
    fit: &'a Fit,
    state: &'a TableState,
    sorted: Option<usize>,
    scroll_x: f32,
    scales: &'a [Option<Scale>],
    next_scales: &'a [Option<Scale>],
    next_shown: Option<&'a [bool]>,
    tree: Option<usize>,
    treed: bool,
    acting: Option<usize>,
    cued: bool,
    opened: Option<&'a BTreeMap<RowKey, bool>>,
    families: &'a Families,
    cx: &'a Ctx<'b>,
}

fn series_of(model: &TableModel, cx: &Ctx<'_>) -> Dealt<RowKey> {
    let Store::Keyed(_) = &model.rows else { return Dealt::default() };
    let who: Vec<usize> = (0..model.columns().len()).filter(|&c| model.look(c).kind == Kind::Who).collect();
    let wanted = (0..model.len()).filter_map(|r| {
        who.iter().find_map(|&c| match model.rows.cell(r, c) {
            TableCell::Who(w) => w.paint.map(|p| (model.rows.key(r).clone(), p)),
            _ => None,
        })
    });
    SeriesColours::new(cx.tokens).deal(wanted)
}

fn same_drawing(a: &Placed, b: &Placed) -> bool {
    a.height == b.height && a.ghost == b.ghost && a.marks == b.marks && a.scrolled == b.scrolled && a.areas == b.areas && a.name == b.name && a.hour == b.hour && a.level == b.level
}

fn place_line(g: &Step<'_, '_>, was: Option<&mut Was<'_>>, pane: &PaneGeo, line: usize, top: f32, height: f32, ghost: bool) -> Placed {
    let l = &g.order.lines[line];
    let kind = match l.kind {
        LineKind::Row => PlacedKind::Row,
        LineKind::Group(_) => PlacedKind::Group,
        LineKind::Gap(..) => PlacedKind::Gap,
    };
    let mut prior = None;
    let mut was = was;
    if let Some(w) = was.as_deref_mut() {
        prior = w.pool.take(pane.index, &l.id);
    }
    let mut p = Placed {
        line,
        pane: pane.index,
        kind,
        id: l.id.clone(),
        key: l.key.clone(),
        row: None,
        top,
        height,
        ghost,
        held: false,
        marks: Vec::new(),
        scrolled: Vec::new(),
        areas: Vec::new(),
        outs: Vec::new(),
        name: String::new(),
        rank: 0,
        level: l.level,
        open: None,
        hour: None,
        cx: None,
        stamp: Stamp::fresh(),
        selected: None,
        lit: None,
        collect: None,
        said: widget_core::tooltip::Seen::new(),
    };
    if crate::feed::of(g.model).is_some() && kind != PlacedKind::Group {
        feed_line(g, pane, line, &mut p);
        if let Some(prior) = prior.filter(|q| same_drawing(q, &p)) {
            p.stamp = prior.stamp;
        }
        return p;
    }
    if kind != PlacedKind::Row {
        divider_line(g, pane, line, &mut p);
        if let Some(prior) = prior.filter(|q| same_drawing(q, &p)) {
            p.stamp = prior.stamp;
        }
        return p;
    }
    let model = g.model;
    let row = l.row as usize;
    let rcx = row_cx(g, pane, line, height, ghost);
    p.row = Some(row);
    let prior = prior.zip(was).filter(|(q, _)| q.cx.as_ref() == Some(&rcx));
    let Some((mut q, w)) = prior else {
        row_own(g, &rcx, line, &mut p);
        for (ci, c) in g.fit.cols.iter().enumerate() {
            p.outs.push(cell_out(g, &rcx, line, ci, c));
        }
        p.cx = Some(rcx);
        return p;
    };
    let prow = q.row.unwrap_or(row);
    let (now, before) = ((&model.rows, row), (&w.model.rows, prow));
    let titled = model.rows.key(row) == w.model.rows.key(prow) && model.rows.info(row).draws_like(w.model.rows.info(prow));
    let whole = titled && model.rows.cells(row).get(INFO + 1..) == w.model.rows.cells(prow).get(INFO + 1..);
    if !titled {
        row_own(g, &rcx, line, &mut p);
        for (ci, c) in g.fit.cols.iter().enumerate() {
            p.outs.push(cell_out(g, &rcx, line, ci, c));
        }
        p.cx = Some(rcx);
        return p;
    }
    let mut context = true;
    if q.outs.len() != g.fit.cols.len() || q.outs.iter().zip(&g.fit.cols).any(|(o, c)| o.column != c.column) {
        q.outs.clear();
        q.outs.extend(g.fit.cols.iter().enumerate().map(|(ci, c)| cell_out(g, &rcx, line, ci, c)));
        context = false;
    } else {
        let next_row = g.next.and_then(|n| n.rows.position(&l.key));
        let was_next_row = w.next.and_then(|n| n.rows.position(&l.key));
        for (ci, c) in g.fit.cols.iter().enumerate() {
            let column = c.column;
            let scaled = g.scales[column].is_none()
                || (g.scales[column] == w.scales[column]
                    && g.next_scales[column] == w.next_scales[column]
                    && revealed(g.next_shown, next_row) == revealed(w.next_shown.as_deref(), was_next_row)
                    && next_unchanged(model, (g.next, next_row), (w.next, was_next_row), column));
            context &= scaled;
            if !(scaled && (whole || unchanged(now, before, Some(&[column])))) {
                q.outs[ci] = cell_out(g, &rcx, line, ci, c);
            }
        }
    }
    if !(whole && context) {
        q.stamp = Stamp::fresh();
    }
    q.line = line;
    q.top = top;
    q.held = false;
    q.row = Some(row);
    q
}

fn revealed(shown: Option<&[bool]>, row: Option<usize>) -> Option<bool> {
    row.map(|r| shown.is_none_or(|s| s.get(r).copied().unwrap_or(true)))
}

fn next_at<'a>(model: &TableModel, (next, row): (Option<&'a TableModel>, Option<usize>), column: usize) -> Option<(&'a TableModel, usize, Option<usize>)> {
    next.zip(row).map(|(n, r)| (n, r, next_column(model, n, column)))
}

fn next_unchanged(model: &TableModel, now: (Option<&TableModel>, Option<usize>), before: (Option<&TableModel>, Option<usize>), column: usize) -> bool {
    match (next_at(model, now, column), next_at(model, before, column)) {
        (None, None) => true,
        (Some((n, r, Some(c))), Some((b, s, Some(d)))) => c == d && unchanged((&n.rows, r), (&b.rows, s), Some(&[c])),
        (Some((_, _, None)), Some((_, _, None))) => true,
        _ => false,
    }
}

fn unchanged(now: (&Store, usize), before: (&Store, usize), columns: Option<&[usize]>) -> bool {
    match (now.0, before.0) {
        (Store::Keyed(a), Store::Keyed(b)) => stamp::unchanged(Some((a, now.1)), Some((b, before.1)), columns),
        _ => {
            let (x, y) = (now.0.cells(now.1), before.0.cells(before.1));
            now.0.key(now.1) == before.0.key(before.1) && columns.map_or(x == y, |cs| cs.iter().all(|&c| x.get(c) == y.get(c)))
        }
    }
}

fn feed_line(g: &Step<'_, '_>, pane: &PaneGeo, line: usize, p: &mut Placed) {
    let model = g.model;
    let l = &g.order.lines[line];
    let start = g.first_visible;
    match l.kind {
        LineKind::Gap(from, through) => {
            let Some((kind, words, spoken)) = gap_said(model, from, through) else { return };
            if kind.is_marker() {
                marker_marks(&words, pane.x, pane.x + pane.width, p.height, g.cx, &mut p.marks);
            } else {
                let gap = &model.spec().gaps[usize::from(from)];
                let words = format!("{} \u{b7} {}", gap.kind.label(), widget_core::date::format_hour_span(gap.first, gap.last.min(model.hour)));
                crate::feed::gap_marks(&words, pane.x, pane.width, p.height, g.cx, &mut p.marks);
            }
            p.areas.push((TableTarget::of_line(&l.id), Rect::new(pane.x, 0.0, pane.x + pane.width, p.height)));
            p.name = spoken;
        }
        LineKind::Row => {
            let row = l.row as usize;
            let info = model.rows.info(row);
            let list = &g.state.list;
            let pointed = list.hover.as_ref().and_then(TableTarget::row) == Some(&l.key);
            let focused = list.keyboard && list.focus.as_ref().and_then(TableTarget::row) == Some(&l.key);
            let hovered = pointed || focused;
            p.row = Some(row);
            p.hour = info.hour;
            p.name = cells::name_of(&info.name).spoken;
            let band = Rect::from_size(pane.x, 0.0, pane.width, p.height);
            p.lit = hovered.then_some(band);
            crate::feed::row_marks(model, g.order, (line, start, g.cued), hovered, band, g.state.choices.density(model), g.cx, (&mut p.marks, &mut p.areas, &mut p.said));
        }
        LineKind::Group(_) => {}
    }
    let list = &g.state.list;
    if list.keyboard && list.focus.as_ref() == Some(&TableTarget::of_line(&l.id)) {
        p.marks.push((ROW, Mark::Focus { rect: p.row_band(pane) }));
    }
}

fn divider_line(g: &Step<'_, '_>, pane: &PaneGeo, line: usize, p: &mut Placed) {
    let cx = g.cx;
    let st = &cx.styles.table;
    let model = g.model;
    let (x0, x1) = (pane.x, pane.x + pane.width);
    let height = p.height;
    let l = &g.order.lines[line];
    match l.kind {
        LineKind::Group(gi) => {
            let group = model.spec().groups.get(usize::from(gi));
            let (label, spoken) = group.map_or_else(|| ("Other".to_owned(), "Other".to_owned()), |gr| {
                let f = cells::name_of(&gr.label);
                (f.drawn, f.spoken)
            });
            let count = l.members;
            let mut x = x0 + st.row_margin_x + st.cell_pad_x;
            if let Some(art) = group.and_then(|g| g.art.as_ref())
                && x + st.flag_w + st.flag_gap < x1
            {
                let rect = Rect::from_size(x, f32::midpoint(height, -st.flag_h), st.flag_w, st.flag_h).round();
                let radius = cx.radius(scene_style::RadiusRole::Mark).min(f32::midpoint(rect.height(), 0.0));
                p.marks.push((ROW, Mark::Art { rect, art: art.clone(), radius, alone: false }));
                x += st.flag_w + st.flag_gap;
            }
            let comparison = model.spec().looks.iter().any(|l| l.subject.is_some() && !l.bars);
            let (title, font, ink) = if comparison {
                (label, TypeRole::LabelStrong, st.accent_ink)
            } else {
                (format!("{label} · {count}"), st.group_font, st.secondary_ink)
            };
            let text = cx.fit_whole(&title, font, (x1 - x).max(0.0));
            let y = baseline(0.0, height, &text);
            p.marks.push((ROW, Mark::Text { origin: Point::new(x.round(), y), text, ink: cx.ink(ink) }));
            if st.show_dividers {
                p.marks.push((ROW, Mark::Rule { rect: Rect::new(x0, height - cx.hairline(), x1, height), role: st.divider }));
            }
            p.name = format!("{spoken}, {}", widget_core::format::counted(count, "row", "rows"));
        }
        LineKind::Gap(from, through) => {
            let Some((kind, words, spoken)) = gap_said(model, from, through) else { return };
            p.areas.push((TableTarget::of_line(&l.id), Rect::new(x0, 0.0, x1, height)));
            p.name = spoken;
            if kind.is_marker() {
                marker_marks(&words, x0, x1, height, cx, &mut p.marks);
                return focus(g, l, x0, x1, height, p);
            }
            let inset = st.row_margin_x;
            let band = Rect::new(x0 + inset, cx.hairline(), x1 - inset, height - cx.hairline());
            p.marks.push((ROW, Mark::Hatch { rect: band }));
            let text = cx.fit_whole(&words, st.missing_font, (band.width() - st.cell_pad_x - st.cell_pad_x).max(0.0));
            p.marks.push((ROW, Mark::Text { origin: Point::new((band.x0 + st.cell_pad_x).round(), baseline(0.0, height, &text)), text, ink: cx.ink(st.missing_ink) }));
        }
        LineKind::Row => {}
    }
    focus(g, l, x0, x1, height, p);
}

fn focus(g: &Step<'_, '_>, l: &Line, x0: f32, x1: f32, height: f32, p: &mut Placed) {
    let list = &g.state.list;
    if list.keyboard && list.focus.as_ref() == Some(&TableTarget::of_line(&l.id)) {
        p.marks.push((ROW, Mark::Focus { rect: Rect::new(x0, 0.0, x1, height) }));
    }
}

fn row_cx(g: &Step<'_, '_>, pane: &PaneGeo, line: usize, height: f32, ghost: bool) -> RowCx {
    let model = g.model;
    let l = &g.order.lines[line];
    let row = l.row as usize;
    let info = model.rows.info(row);
    let key = &l.key;
    let list = &g.state.list;
    let hovered = list.hover.as_ref().and_then(TableTarget::row) == Some(key);
    let focused = list.keyboard && list.focus.as_ref().and_then(TableTarget::row) == Some(key);
    let by_date = model.spec().log.is_some_and(|lg| lg.by_date);
    let day = |li: usize| -> Option<(i32, bool)> {
        let ln = g.order.lines.get(li)?;
        if !ln.is_row() || ln.level != 1 {
            return None;
        }
        let i = model.rows.info(ln.row as usize);
        i.hour.map(|h| (h.div_euclid(cells::hours_per_day()), i.live))
    };
    let me_day = day(line);
    let span = g.order.panes.get(pane.index).map_or(0..g.order.lines.len(), |r| r.start as usize..r.end as usize);
    let new_day = line == g.first_visible || g.fit.stacked_log || !(by_date && l.level == 1 && line > span.start && me_day.is_some() && day(line - 1) == me_day);
    let after = g.order.lines[line + 1..span.end.max(line + 1)].iter().position(|x| x.level <= 1).map(|k| line + 1 + k);
    let day_end = me_day.is_some() && after.is_none_or(|n| day(n) != me_day);
    let rule = line + 1 < span.end && if by_date { day_end || info.live } else { g.order.lines[line + 1].level <= 1 };
    let next_rank = match (g.fit.markers, g.next_order, g.next) {
        (true, Some(no), Some(n)) => n.rows.position(key).and_then(|r| no.line_of(r)).map(|nl| no.lines[nl].rank),
        _ => None,
    };
    let shown = |k: &Arc<str>| g.fit.cols.iter().find(|c| model.columns()[c.column].key == *k).map(|c| c.column);
    let cell_focus = if focused { g.state.cell.as_ref().and_then(shown) } else { None };
    RowCx {
        x: pane.x,
        width: pane.width,
        height,
        ghost,
        rank: l.rank,
        tied: tied(&g.order, line),
        unranked: g.fit.rank_w > 0.0 && g.order.unranked.is_some() && l.level == 1 && !info.total,
        next_rank,
        level: l.level,
        open: (info.branch && g.families.opens(row)).then(|| match g.opened {
            Some(opened) => opened.get(key).copied().unwrap_or(false),
            None => order::is_open(&model.rows, row, &g.state.open),
        }),
        followed: model.spec().emphasis && model.spec().followed.as_ref() == Some(key),
        hovered,
        pointed: list.hover.clone().filter(|t| t.is_action() && t.row() == Some(key)),
        focused,
        cell_focus,
        new_day,
        rule,
        series: g.series.get(key),
        heading: model.heading(row),
        quiet: if g.families.parent.get(row).copied().flatten().is_some() { g.fit.cols.iter().map(|c| g.families.repeats(model, row, c.column)).collect() } else { Vec::new() },
    }
}

fn tied(order: &Ordered, line: usize) -> bool {
    let rank = order.lines[line].rank;
    let shares = |at: Option<usize>| at.and_then(|k| order.lines.get(k)).is_some_and(|n| n.is_row() && n.level == 1 && n.rank == rank);
    shares(line.checked_sub(1)) || shares(Some(line + 1))
}

pub(crate) fn ranked(order: &Ordered, line: usize) -> String {
    let rank = order.lines[line].rank;
    if tied(order, line) { format!("={rank}") } else { rank.to_string() }
}

fn row_own(g: &Step<'_, '_>, r: &RowCx, line: usize, p: &mut Placed) {
    let cx = g.cx;
    let st = &cx.styles.table;
    let model = g.model;
    let l = &g.order.lines[line];
    let row = l.row as usize;
    let info = model.rows.info(row);
    let (x0, x1, height) = (r.x, r.x + r.width, r.height);
    p.rank = l.rank;
    p.hour = info.hour;
    p.open = r.open;
    p.name = cells::name_of(&info.name).spoken;
    let band = Rect::new(x0, 0.0, x1, height);
    if r.followed {
        p.selected = Some(band);
    } else if r.hovered {
        p.lit = Some(band);
    }
    if st.show_dividers && r.rule && !info.total {
        let inset = st.row_margin_x + st.cell_pad_x;
        p.marks.push((ROW, Mark::Rule { rect: Rect::new(x0 + inset, height - cx.hairline(), x1 - inset, height), role: st.divider }));
    }
    if info.total {
        p.marks.push((ROW, Mark::Rule { rect: Rect::new(x0, height - cx.hairline(), x1, height), role: st.head_rule }));
    }
    if r.focused && r.cell_focus.is_none() {
        p.marks.push((ROW, Mark::Focus { rect: band }));
    }
    p.areas.push((TableTarget::Row(l.key.clone()), band));
    if let Some(names) = &info.band {
        band_marks(g, x0, height, names, p);
    }
    let hot = r.hovered || r.focused;
    let collect = info.collect.as_ref().map(|c| cx.collects(&c.into, &c.option, l.key.as_str()));
    let cue = row_acts(model, row, cx).then(|| widget_core::paint::drill_cue(cx));
    let buttons = collect.is_some();
    let cue_at = |end: f32, text: &ShapedText| Point::new((end - cx.space(scene_style::SpaceRole::Xs) - text.width).round(), baseline(0.0, height, text));
    match actions_end(g, x0) {
        Some((end, pinned)) if buttons || cue.is_some() => {
            let own = if pinned { &mut p.marks } else { &mut p.scrolled };
            if let Some(on) = collect {
                p.collect = Some((collect_marks(&l.key, end, height, on, (hot, r.pointed.as_ref()), cx, own, &mut p.areas), on));
            }
            if let Some((text, ink)) = cue.filter(|_| !(hot && buttons)) {
                own.push((ROW, Mark::Text { origin: cue_at(end, &text), text, ink }));
            }
        }
        _ => {
            if let Some((text, ink)) = cue {
                p.marks.push((ROW, Mark::Text { origin: cue_at(x1, &text), text, ink }));
            }
        }
    }
    if r.unranked {
        let text = cx.shape(widget_core::missing::BLANK_VALUE, st.rank_font, None);
        let x = x0 + cx.space(scene_style::SpaceRole::Xs);
        p.marks.push((RANK, Mark::Text { origin: Point::new(x.round(), baseline(0.0, height, &text)), text, ink: cx.ink(st.rank_ink) }));
        p.marks.push((ROW, Mark::Shown { field: Field::Rank, shown: Shown::Withheld }));
    }
    if g.fit.rank_w > 0.0 && l.rank > 0 {
        p.marks.push((ROW, Mark::Shown { field: Field::Rank, shown: Shown::Exact }));
        let text = cx.shape(&ranked(&g.order, line), st.rank_font, None);
        let x = x0 + cx.space(scene_style::SpaceRole::Xs);
        p.marks.push((RANK, Mark::Text { origin: Point::new(x.round(), baseline(0.0, height, &text)), text, ink: cx.ink(st.rank_ink) }));
    }
    for c in &g.fit.cols {
        let target = if c.pinned { &mut p.marks } else { &mut p.scrolled };
        if r.cell_focus == Some(c.column) {
            target.push((CELL, Mark::Focus { rect: cell_rect(g, r, c) }));
        }
    }
}

fn telling(model: &TableModel, column: usize) -> bool {
    !matches!(model.look(column).kind, Kind::Mark | Kind::Action)
}

#[derive(Default)]
struct Families {
    parent: Vec<Option<usize>>,
    children: Vec<Vec<usize>>,
    shown: Vec<bool>,
    printed: Vec<std::cell::OnceCell<String>>,
    alike: Vec<std::cell::OnceCell<bool>>,
    columns: usize,
    name: Option<usize>,
}

fn reports(cell: &TableCell) -> bool {
    use crate::model::{FlagList, Icons};
    let value = |v: &widget_core::Value| matches!(v, widget_core::Value::NotRecorded(_) | widget_core::Value::Partial { .. });
    let text = |t: &widget_core::TextValue| matches!(t, widget_core::TextValue::NotRecorded(_) | widget_core::TextValue::Partial { .. });
    let who = |w: &crate::model::Who| text(&w.name) || w.sub.as_ref().is_some_and(text);
    match cell {
        TableCell::Info(_) | TableCell::Blank | TableCell::Action(_) | TableCell::Mark(_) => false,
        TableCell::Figure(f) => value(&f.value) || f.of.as_ref().is_some_and(value),
        TableCell::Text(t, _) => text(t),
        TableCell::Who(w) => who(w),
        TableCell::Status(s) => text(&s.word),
        TableCell::Hour(v) | TableCell::Flags(FlagList::Absent(v)) | TableCell::Icons(Icons::Absent(v)) => value(v),
        TableCell::WinRate(w) => value(&w.won) || value(&w.lost),
        TableCell::Pair(p) => value(&p.a) || value(&p.b),
        TableCell::Flags(FlagList::Listed(list, partial)) => partial.is_some() || list.iter().any(who),
        TableCell::Icons(Icons::Listed(list, partial)) => partial.is_some() || list.iter().any(|icon| icon.detail.as_ref().is_some_and(text)),
    }
}

impl Families {
    fn of(model: &TableModel) -> Self {
        let rows = model.len();
        let parent: Vec<Option<usize>> = (0..rows).map(|row| model.rows.info(row).parent.as_ref().and_then(|key| model.rows.position(key)).filter(|&p| p != row)).collect();
        if parent.iter().all(Option::is_none) {
            return Self { parent, ..Self::default() };
        }
        let columns = model.columns().len();
        let visible = order::shown_rows(&model.rows, model.hour);
        let shown: Vec<bool> = (0..rows).map(|row| visible.as_ref().is_none_or(|v| v[row])).collect();
        let mut children = vec![Vec::new(); rows];
        for (row, p) in parent.iter().enumerate().filter(|&(row, _)| shown[row]) {
            if let Some(p) = *p {
                children[p].push(row);
            }
        }
        let name = (crate::model::INFO + 1..columns).find(|&column| matches!(model.look(column).kind, Kind::Who | Kind::Text));
        let families = Self { parent, children, shown, printed: vec![std::cell::OnceCell::new(); rows * columns], alike: vec![std::cell::OnceCell::new(); rows * columns], columns, name };
        let mut related: Vec<bool> = families.parent.iter().map(Option::is_some).collect();
        families.parent.iter().flatten().for_each(|&p| related[p] = true);
        for row in (0..rows).filter(|&row| related[row]) {
            for column in (0..columns).filter(|&column| reports(model.rows.cell(row, column))) {
                families.said(model, row, column);
            }
        }
        families
    }

    fn said(&self, model: &TableModel, row: usize, column: usize) -> &str {
        self.printed[row * self.columns + column].get_or_init(|| {
            if column == crate::model::INFO {
                return String::new();
            }
            if let TableCell::Hour(hour) = model.rows.cell(row, column)
                && let Some(day) = cells::day_of(hour)
            {
                return day;
            }
            crate::facts::compose(model, row, column, None).items().iter().map(|item| item.text().drawn.as_str()).collect::<Vec<_>>().join(" ")
        })
    }

    fn opens(&self, row: usize) -> bool {
        self.children.get(row).is_some_and(|children| !children.is_empty())
    }

    fn shared(&self, model: &TableModel, parent: usize, column: usize) -> bool {
        *self.alike[parent * self.columns + column].get_or_init(|| self.children[parent].iter().all(|&child| self.said(model, child, column) == self.said(model, parent, column)))
    }

    fn repeats(&self, model: &TableModel, row: usize, column: usize) -> bool {
        let Some(p) = self.parent.get(row).copied().flatten() else { return false };
        if !telling(model, column) || self.name == Some(column) {
            return false;
        }
        let said = |row: usize| self.said(model, row, column);
        let filler = |text: &str| text.is_empty() || text == crate::facts::NONE;
        let named = matches!(model.look(column).kind, Kind::Text | Kind::Status) && self.name.is_some_and(|name| name != column && said(row) == self.said(model, row, name));
        let (cell, above) = (model.rows.cell(row, column), model.rows.cell(p, column));
        let unread = cell.unrecorded().is_some() || cell.shown_values().any(|v| matches!(v, widget_core::Value::NotRecorded(_) | widget_core::Value::Pending(_)));
        let ditto = model.spec().log.is_some() && !said(row).is_empty() && said(row) == said(p);
        let unfit = !cell.applies() && model.look(column).kind.numeric() && said(row) == crate::facts::NONE;
        ditto || unfit || (filler(said(row)) && !unread && !filler(said(p))) || (!cell.applies() && above.applies()) || named || self.shared(model, p, column)
    }

    fn adding(&self, model: &TableModel) -> Vec<bool> {
        let mut adds = vec![false; model.len()];
        for (row, p) in self.parent.iter().enumerate() {
            let Some(p) = *p else { continue };
            if !adds[p] && self.shown[row] && self.tells(model, row) {
                adds[p] = true;
            }
        }
        adds
    }

    fn tells(&self, model: &TableModel, row: usize) -> bool {
        (crate::model::INFO + 1 + 1..model.columns().len()).any(|column| telling(model, column) && !self.repeats(model, row, column))
    }

    fn drawing(&self, model: &TableModel) -> Vec<bool> {
        let named = |row: usize| self.name.is_some_and(|name| !matches!(self.said(model, row, name), "" | crate::facts::NONE));
        let mut draws = vec![false; model.len()];
        for (row, p) in self.parent.iter().enumerate() {
            let Some(p) = *p else { continue };
            if self.shown[row] && (named(row) || self.tells(model, row)) {
                draws[p] = true;
            }
        }
        draws
    }
}

fn cell_rect(g: &Step<'_, '_>, r: &RowCx, c: &Col) -> Rect {
    let left = r.x - if c.pinned { 0.0 } else { g.scroll_x };
    if !g.fit.stacked_log {
        return Rect::from_size(left + c.x, 0.0, c.width, r.height);
    }
    let st = &g.cx.styles.table;
    let right = left + g.fit.content;
    let middle = f32::midpoint(r.height, 0.0).round();
    let date_end = (left + g.cx.text.width("30 May 1948", &g.cx.ty(TypeRole::Label)) + st.cell_pad_x + st.cell_pad_x + st.flag_gap).ceil().min(right);
    match g.model.look(c.column).kind {
        Kind::Who | Kind::Text if g.fit.cols.get(1).is_some_and(|name| name.column == c.column) => Rect::new(left, 0.0, right, middle),
        Kind::Date => Rect::new(left, middle, date_end, r.height),
        _ => Rect::new(date_end, middle, right, r.height),
    }
}

fn cell_out(g: &Step<'_, '_>, r: &RowCx, line: usize, ci: usize, c: &Col) -> CellOut {
    let cx = g.cx;
    let st = &cx.styles.table;
    let model = g.model;
    let l = &g.order.lines[line];
    let row = l.row as usize;
    let info = model.rows.info(row);
    let cell_rect = cell_rect(g, r, c);
    let height = cell_rect.height();
    let tree_cell = Some(ci) == g.tree && g.treed;
    let open = r.open == Some(true);
    let (cx0, cx1) = (cell_rect.x0, cell_rect.x1);
    let (x0c, x1c) = (cx0 + c.lead + c.pad, cx1 - c.trail - c.pad);
    let next_row = g.next.and_then(|n| n.rows.position(&l.key));
    let next = g.next.zip(next_row).filter(|&(_, nr)| revealed(g.next_shown, Some(nr)) == Some(true)).and_then(|(n, nr)| next_column(model, n, c.column).map(|nc| (n, nr, nc, g.next_scales[c.column])));
    let mut cc = CellCx {
        model,
        series: g.series,
        row,
        next,
        scale: g.scales[c.column],
        column: c.column,
        col: c,
        x0: x0c,
        x1: x1c,
        cell_x0: cx0,
        cell_x1: cx1,
        top: cell_rect.y0,
        height,
        indent: 0.0,
        muted: info.muted || cell_rect.y0 > 0.0,
        strong: info.total || model.rows.cell(row, c.column).figure().is_some_and(|f| f.strong),
        new_day: r.new_day,
        hover: r.hovered,
        sorted: g.sorted == Some(c.column),
        density: g.state.choices.density(model),
        cx,
        marks: Vec::new(),
        areas: Vec::new(),
        partial: false,
        sub_whole: false,
        drawn_value: None,
    };
    if tree_cell {
        let lane = st.tree_indent;
        let indent = fit::tree_offset(model, row, cx);
        if r.open.is_some() {
            let cxp = (cc.x0 + indent + f32::midpoint(lane, 0.0)).round();
            let my = f32::midpoint(height, 0.0).round();
            let s = st.chevron_size;
            let ink = cx.ink(st.chevron_mark);
            let w = cx.hairline() + cx.hairline();
            let half = f32::midpoint(s, 0.0);
            let (a, b, c2) = if open {
                (Point::new(cxp - s, my - half), Point::new(cxp, my + half), Point::new(cxp + s, my - half))
            } else {
                (Point::new(cxp - half, my - s), Point::new(cxp + half, my), Point::new(cxp - half, my + s))
            };
            cc.marks.push(Mark::Line { from: a, to: b, width: w, colour: ink });
            cc.marks.push(Mark::Line { from: b, to: c2, width: w, colour: ink });
            cc.areas.push((TableTarget::Toggle(l.key.clone()), Rect::new(cc.x0 + indent - f32::midpoint(st.cell_pad_x, 0.0), 0.0, cc.x0 + indent + lane, r.height)));
        }
        cc.indent = indent + lane;
    }
    let kind = model.look(c.column).kind;
    if info.band.is_some() && kind != Kind::Who {
        return CellOut { column: c.column, pinned: c.pinned, marks: Vec::new(), areas: vec![(TableTarget::Cell(l.key.clone(), model.columns()[c.column].key.clone()), cell_rect)], spoken: None, art: Vec::new(), partial: true, sub_whole: false };
    }
    if Some(ci) == g.acting {
        let at_rest = if row_acts(model, row, cx) { widget_core::paint::drill_cue_width(cx) } else { 0.0 };
        let room = if g.fit.buttons_over && !(r.hovered || r.focused) { at_rest } else { actions_width(model, row, cx) };
        cc.x1 = (cc.x1 - room).max(cc.x0);
    }
    let placed = cells::place(&mut cc, &g.fit.cols);
    let CellCx { mut marks, mut areas, partial, sub_whole, .. } = cc;
    if (!tree_cell || r.open.is_none()) && r.quiet.get(ci).copied().unwrap_or(false) {
        marks.retain(Mark::is_shown);
    }
    areas.insert(0, (TableTarget::Cell(l.key.clone(), model.columns()[c.column].key.clone()), cell_rect));
    let spoken = placed.spoken.map(|s| Spoken { rect: cell_rect, ..s });
    CellOut { column: c.column, pinned: c.pinned, marks, areas, spoken, art: placed.art, partial, sub_whole }
}

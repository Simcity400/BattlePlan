use std::sync::Arc;

use scene_marks::{Key, Rect, Stamp};
use widget_core::date::format_day;
use widget_core::fit::{Priority, Slot, allocate, sample_widest_with};
use widget_core::model::{Cell, RowKey, Table};
use widget_core::stamp::{At, row_stamp, unchanged};
use widget_core::{Ctx, ListState, Look, Previous, Rows};

use crate::draw::{self, HeroDrawn, Mark, Spoken};
use crate::facts::{Cols, Meters, RowFacts, cell, compose, hero, kind, text_of, words};
use crate::family::Card;
use crate::model::{ArtShape, CardModel, CardSpec, RowKind};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum CardTarget {
    Hero(Arc<str>),
    Row(RowKey),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardState {
    pub list: ListState<CardTarget>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ids {
    pub slot: Key,
    pub group: Key,
    pub node: Key,
    pub marks: Key,
}

impl Ids {
    pub fn row(key: &RowKey) -> Self {
        let k = key.as_str();
        Ids { slot: Key::of(("card", "row", k)), group: Key::of(("card", "group", k)), node: Key::of(("card", "node", k)), marks: Key::of(("card", "marks", k)) }
    }

    pub fn hero(key: &str) -> Self {
        Ids { slot: head_slot(), group: Key::of(("card", "hero group", key)), node: Key::of(("card", "hero node", key)), marks: Key::of(("card", "hero marks", key)) }
    }
}

pub fn head_slot() -> Key {
    Key::of(("card", "head"))
}

pub fn flag_group() -> Key {
    Key::of(("card", "flag"))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Geo {
    pub compact: bool,
    pub item_height: f32,
    pub date: Option<f32>,
    pub date_w: f32,
    pub flag: Option<(f32, f32)>,
    pub art: Option<(f32, (f32, f32))>,
    pub title: (f32, f32),
    pub place: Option<(f32, f32)>,
    pub meter: Option<(f32, f32)>,
    pub figure: Option<(f32, f32)>,
    pub state: Option<(f32, f32)>,
    pub gutter: (f32, f32),
    pub span: (f32, f32),
    pub meter_room: f32,
    pub meter_figure: f32,
    pub item_meter_figure: f32,
}

#[derive(Clone, Copy, Debug, Default)]
struct Measured {
    title: f32,
    date: f32,
    figure: f32,
    state: f32,
}

pub fn art_size(shape: ArtShape, cx: &Ctx<'_>) -> (f32, f32) {
    let st = &cx.styles.card;
    match shape {
        ArtShape::Icon => (st.art_icon, st.art_icon),
        ArtShape::Square => (st.art_square, st.art_square),
        ArtShape::Wide => (st.art_wide_w, st.art_wide_h),
        ArtShape::Portrait => (st.art_portrait_w, st.art_portrait_h),
    }
}

impl Geo {
    pub fn of(spec: &CardSpec, body: Rect, has: (bool, bool), figures: (f32, f32), cx: &Ctx<'_>) -> Self {
        Self::of_measured(spec, body, has, figures, Measured::default(), cx)
    }

    fn of_measured(spec: &CardSpec, body: Rect, has: (bool, bool), figures: (f32, f32), measured: Measured, cx: &Ctx<'_>) -> Self {
        let st = &cx.styles.card;
        let x0 = (body.x0 + st.pad_x).min(body.x1);
        let x1 = (body.x1 - st.pad_x).max(x0);
        let total = (x1 - x0).max(0.0);
        let compact = body.width() < st.compact_below && spec.place;
        let item_height = match spec.art {
            Some(ArtShape::Icon) => st.item_short_height,
            Some(ArtShape::Portrait) => st.item_tall_height,
            _ => st.item_height,
        };
        let (flag_col, flag_inset) = if compact { (st.narrow_flag_column, st.narrow_flag_inset) } else { (st.item_flag_column, st.item_flag_inset) };
        let art_dims = spec.art.map(|shape| art_size(shape, cx));

        let mut fixed_left = 0.0;
        let flag_fits = spec.flag && fixed_left + flag_col <= total;
        if flag_fits {
            fixed_left += flag_col;
        }
        let art_fits = art_dims.is_some_and(|(w, _)| fixed_left + w <= total);
        if let Some((w, _)) = art_dims.filter(|_| art_fits) {
            fixed_left += w + st.gap;
        }
        let budget = (total - fixed_left).max(0.0);

        let mut gaps = 0.0;
        let date_on = spec.date && budget - gaps > st.date_gap;
        if date_on {
            gaps += st.date_gap;
        }
        let state_on = spec.state && budget - gaps > st.gap;
        if state_on {
            gaps += st.gap;
        }
        let figure_on = !compact && has.0 && budget - gaps > st.gap;
        if figure_on {
            gaps += st.gap;
        }
        let flex = (budget - gaps).max(0.0);

        let state_cap = if compact { st.state_width.min(st.state_narrow) } else { st.state_width };
        let date_desired = if measured.date > 0.0 { measured.date.ceil().clamp(st.date_width, st.date_max_width) } else { st.date_width };
        let figure_desired = if measured.figure > 0.0 { measured.figure.ceil().min(st.figure_width) } else { st.figure_width };
        let state_desired = if measured.state > 0.0 { measured.state.ceil().min(state_cap) } else { state_cap };
        let slots = [
            Slot { min: st.title_min, desired: measured.title.ceil().max(st.title_min), max: flex, priority: Priority::Primary, grow: true },
            if date_on {
                Slot { min: st.date_width, desired: date_desired, max: st.date_max_width, priority: Priority::Secondary, grow: false }
            } else {
                Slot { min: 0.0, desired: 0.0, max: 0.0, priority: Priority::Secondary, grow: false }
            },
            if figure_on {
                Slot { min: st.figure_min_width, desired: figure_desired, max: st.figure_width, priority: Priority::Secondary, grow: false }
            } else {
                Slot { min: 0.0, desired: 0.0, max: 0.0, priority: Priority::Secondary, grow: false }
            },
            if state_on {
                Slot { min: st.state_min_width, desired: state_desired, max: state_cap, priority: Priority::Secondary, grow: false }
            } else {
                Slot { min: 0.0, desired: 0.0, max: 0.0, priority: Priority::Secondary, grow: false }
            },
        ];
        let mut allocated = allocate(flex, &slots).into_iter();
        let _title_alloc = allocated.next().unwrap_or(0.0);
        let date_alloc = allocated.next().unwrap_or(0.0).round();
        let figure_alloc = allocated.next().unwrap_or(0.0).round();
        let state_alloc = allocated.next().unwrap_or(0.0).round();

        let mut left = x0;
        let date = (date_on && date_alloc > 0.0 && left + date_alloc <= x1).then(|| {
            let at = left;
            left += date_alloc + st.date_gap;
            at
        });
        let date_w = if date.is_some() { date_alloc } else { 0.0 };
        let flag = (flag_fits && left + flag_col <= x1).then(|| {
            let at = left;
            left += flag_col;
            (at, flag_inset)
        });
        let art = art_dims.and_then(|size| {
            (art_fits && left + size.0 <= x1).then(|| {
                let at = left;
                left += size.0 + st.gap;
                (at, size)
            })
        });
        let title_x = left.min(x1);
        let mut right = x1;
        let state = (state_on && state_alloc > 0.0 && right - state_alloc >= title_x).then(|| {
            let at = (right - state_alloc, state_alloc);
            right = at.0 - st.gap;
            at
        });
        let figure = (figure_on && figure_alloc > 0.0 && right - figure_alloc >= title_x).then(|| {
            let at = (right - figure_alloc, figure_alloc);
            right = at.0 - st.gap;
            at
        });
        let meter_w = if compact || !has.1 { 0.0 } else { st.item_meter_width.min(right - title_x - st.title_min - st.gap).max(0.0) };
        let meter = (meter_w > 0.0).then(|| {
            let at = (right - meter_w, right);
            right = at.0 - st.gap;
            at
        });
        let mut title_w = (right - title_x).max(0.0);
        let place = (spec.place && !compact).then(|| {
            title_w = title_w.min(st.title_min.max((title_w * st.title_ratio).round()));
            let px = title_x + title_w + st.gap;
            (px, (right - px).max(0.0))
        });
        let gutter = (x0, if spec.gutter { (x0 + st.gutter_width).min(x1) } else { x0 });
        let span = (if spec.gutter { (x0 + st.gutter_width + st.gutter_gap).min(x1) } else { x0 }, x1);
        let meter_room = if spec.gutter { (body.width() - st.gutter_width - st.gutter_gap).max(0.0) } else { body.width() };
        Geo { compact, item_height, date, date_w, flag, art, title: (title_x, title_w), place, meter, figure, state, gutter, span, meter_room, meter_figure: figures.0, item_meter_figure: figures.1 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub index: usize,
    pub key: RowKey,
    pub kind: RowKind,
    pub top: f32,
    pub height: f32,
    pub focused: bool,
    pub hovered: bool,
    pub marks: Vec<Mark>,
    pub spoken: Spoken,
    pub unshown: Vec<(&'static str, Arc<str>)>,
    pub date: Option<i32>,
    pub ids: Ids,
    pub stamp: Stamp,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedHero {
    pub key: Arc<str>,
    pub rect: Rect,
    pub focused: bool,
    pub hovered: bool,
    pub drawn: HeroDrawn,
    pub ids: Ids,
    pub stamp: Stamp,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    pub height: f32,
    pub flag: Option<(Rect, widget_core::Art)>,
    pub flag_marks: Vec<Mark>,
    pub flag_stamp: Stamp,
    pub heroes: Vec<PlacedHero>,
}

#[derive(Clone, Debug)]
pub struct CardLayout {
    pub body: Rect,
    pub cols: Cols,
    pub meter_cols: widget_meter::Cols,
    pub geo: Geo,
    pub head: Head,
    pub head_top: f32,
    pub tops: Vec<(f32, f32)>,
    pub viewport: f32,
    pub extent: f32,
    pub scroll: f32,
    pub visible: Vec<Placed>,
}

impl CardLayout {
    pub fn content_top(&self) -> f32 {
        self.body.y0 - self.scroll
    }

    pub fn row_rect(&self, i: usize) -> Rect {
        let (top, h) = self.tops.get(i).copied().unwrap_or_default();
        let y = self.content_top() + top;
        Rect::new(self.body.x0, y, self.body.x1, y + h)
    }

    pub fn hero_rect(&self, key: &str) -> Option<Rect> {
        let h = self.head.heroes.iter().find(|h| &*h.key == key)?;
        let dy = self.content_top() + self.head_top;
        Some(Rect::new(h.rect.x0, h.rect.y0 + dy, h.rect.x1, h.rect.y1 + dy))
    }

    pub fn placed(&self, key: &RowKey) -> Option<&Placed> {
        self.visible.iter().find(|p| &p.key == key)
    }

    pub fn rows<'a>(&'a self, model: &'a CardModel) -> RowsOf<'a> {
        RowsOf { model, layout: self }
    }
}

pub struct RowsOf<'a> {
    model: &'a CardModel,
    layout: &'a CardLayout,
}

impl RowsOf<'_> {
    fn heroes(&self) -> usize {
        self.model.spec.0.heroes.len()
    }
}

impl Rows<CardTarget> for RowsOf<'_> {
    fn len(&self) -> usize {
        self.heroes() + self.model.rows.len()
    }

    fn target(&self, index: usize) -> CardTarget {
        match index.checked_sub(self.heroes()) {
            None => CardTarget::Hero(self.model.spec.0.heroes[index].key.clone()),
            Some(i) => CardTarget::Row(self.model.rows.rows()[i].key.clone()),
        }
    }

    fn position(&self, target: &CardTarget) -> Option<usize> {
        match target {
            CardTarget::Hero(k) => self.model.spec.0.heroes.iter().position(|h| &h.key == k),
            CardTarget::Row(k) => {
                let i = self.model.rows.position(k)?;
                (kind(&self.model.rows, &self.layout.cols, i) != RowKind::Section).then_some(self.heroes() + i)
            }
        }
    }

    fn is_heading(&self, index: usize) -> bool {
        index.checked_sub(self.heroes()).is_some_and(|i| kind(&self.model.rows, &self.layout.cols, i) == RowKind::Section)
    }

    fn span(&self, index: usize) -> (f32, f32) {
        match index.checked_sub(self.heroes()) {
            None => {
                let key = &self.model.spec.0.heroes[index].key;
                self.layout.head.heroes.iter().find(|h| &h.key == key).map_or((self.layout.head_top, self.layout.head.height), |h| (self.layout.head_top + h.rect.y0, h.rect.height()))
            }
            Some(i) => self.layout.tops.get(i).copied().unwrap_or_default(),
        }
    }

    fn name(&self, index: usize) -> &str {
        match index.checked_sub(self.heroes()) {
            None => &self.model.spec.0.heroes[index].label,
            Some(i) => {
                let c = if kind(&self.model.rows, &self.layout.cols, i) == RowKind::Item { self.layout.cols.title } else { self.layout.cols.gutter };
                cell(&self.model.rows, i, c).text().and_then(crate::facts::words).unwrap_or("")
            }
        }
    }

    fn viewport(&self) -> f32 {
        self.layout.viewport
    }

    fn extent(&self) -> f32 {
        self.layout.extent
    }
}

pub fn layout(model: &CardModel, next: Option<&CardModel>, state: &CardState, body: Rect, cx: &Ctx<'_>) -> CardLayout {
    layout_from(model, next, state, body, cx, None)
}

pub fn relayout(model: &CardModel, next: Option<&CardModel>, state: &CardState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, Card>) -> CardLayout {
    layout_from(model, next, state, body, cx, Some(previous))
}

fn at<'a>(t: &'a Table, hint: usize, key: &RowKey) -> Option<At<'a, Cell>> {
    match t.rows().get(hint) {
        Some(r) if r.key == *key => Some((t, hint)),
        _ => t.position(key).map(|i| (t, i)),
    }
}

fn meter_key<'a>(t: &'a Table, cols: &Cols, i: usize) -> Option<&'a RowKey> {
    cell(t, i, cols.meter).key()
}

fn meter_at<'a>(m: Option<&'a CardModel>, key: Option<&RowKey>) -> Option<At<'a, Cell>> {
    let (m, k) = (m?, key?);
    m.meters.rows.position(k).map(|j| (&m.meters.rows, j))
}

fn measure_columns(model: &CardModel, cols: &Cols, has_figure: bool, cx: &Ctx<'_>) -> Measured {
    let t = &model.rows;
    let st = &cx.styles.card;
    let spec = &model.spec.0;
    let sample = cx.styles.frame.label_sample_count as usize;
    let items: Vec<usize> = (0..t.len()).filter(|&i| kind(t, cols, i) == RowKind::Item).collect();
    if items.is_empty() {
        return Measured::default();
    }
    let title_style = cx.ty(if spec.strong { st.title_strong_font } else { st.title_font });
    let sub_style = cx.ty(st.sub_font);
    let title = sample_widest_with(
        &items,
        sample,
        |&i| {
            let tl = cell(t, i, cols.title).text().and_then(words).map_or(0, str::len);
            let sl = cell(t, i, cols.sub).text().and_then(words).map_or(0, str::len);
            tl.max(sl)
        },
        |&i| {
            let tw = cell(t, i, cols.title).text().and_then(words).map_or(0.0, |s| cx.text.width(s, &title_style));
            let sw = cell(t, i, cols.sub).text().and_then(words).map_or(0.0, |s| {
                cx.text.width(s, &sub_style) + if cell(t, i, cols.sub_art).art().is_some() { st.sub_flag_w + st.sub_flag_gap } else { 0.0 }
            });
            tw.max(sw)
        },
    );
    let date = if spec.date {
        let date_style = cx.ty(st.date_font);
        sample_widest_with(
            &items,
            sample,
            |&i| match cell(t, i, cols.date) {
                Cell::Int(_) => 1,
                Cell::Text(tv) => words(tv).map_or(1, str::len),
                _ => 0,
            },
            |&i| match cell(t, i, cols.date) {
                Cell::Int(h) => i32::try_from(*h).ok().map_or(0.0, |h| cx.text.width(&format_day(h), &date_style)),
                Cell::Text(tv) => {
                    let f = text_of(tv, "Date");
                    if f.look.is_missing() { st.date_width } else { cx.text.width(&f.drawn, &date_style) }
                }
                _ => 0.0,
            },
        )
    } else {
        0.0
    };
    let tab = st.tab_gap + cx.styles.table.partial_tab_w;
    let figure = if has_figure {
        let fig_style = cx.ty(st.figure_font);
        sample_widest_with(
            &items,
            sample,
            |&i| cell(t, i, cols.figure).text().map_or(0, |tv| words(tv).map_or(1, str::len)),
            |&i| {
                cell(t, i, cols.figure).text().map_or(0.0, |tv| {
                    let f = text_of(tv, "Figure");
                    if f.look.is_missing() {
                        st.figure_min_width
                    } else {
                        cx.text.width(&f.drawn, &fig_style) + if f.look == Look::Partial { tab } else { 0.0 }
                    }
                })
            },
        )
    } else {
        0.0
    };
    let state = if spec.state {
        let state_style = cx.ty(st.state_font);
        let lead = st.state_dot + st.state_gap;
        sample_widest_with(
            &items,
            sample,
            |&i| cell(t, i, cols.state).text().map_or(0, |tv| words(tv).map_or(1, str::len)),
            |&i| {
                cell(t, i, cols.state).text().map_or(0.0, |tv| {
                    let f = text_of(tv, "State");
                    lead + cx.text.width(&f.drawn, &state_style) + if f.look == Look::Partial { tab } else { 0.0 }
                })
            },
        )
    } else {
        0.0
    };
    Measured { title, date, figure, state }
}

fn height_of(t: &Table, cols: &Cols, i: usize, row_kind: RowKind, spec: &CardSpec, geo: &Geo, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.card;
    match row_kind {
        RowKind::Section => st.section_height,
        RowKind::List | RowKind::Meter => st.meter_height,
        RowKind::Item => {
            let has_date = !matches!(cell(t, i, cols.date), Cell::Empty);
            let shift = if geo.date.is_some() && !has_date { -(geo.date_w + st.date_gap) } else { 0.0 };
            let tw = geo.title.1 - shift;
            let has_place = !matches!(cell(t, i, cols.place), Cell::Empty);
            let two = !matches!(cell(t, i, cols.sub), Cell::Empty)
                || !matches!(cell(t, i, cols.sub_art), Cell::Empty)
                || (geo.compact && has_place);
            let font = if spec.strong { st.title_strong_font } else { st.title_font };
            let wrapped = cell(t, i, cols.title)
                .text()
                .is_some_and(|tv| draw::wrapped_title_lines(&text_of(tv, "Name"), font, tw, cx).is_some());
            if wrapped && two {
                geo.item_height.max(st.item_wrapped_sub_height)
            } else if wrapped {
                geo.item_height.max(st.item_wrapped_height)
            } else if two {
                geo.item_height.max(st.item_height)
            } else {
                geo.item_height
            }
        }
    }
}

struct Prior<'a> {
    model: &'a CardModel,
    next: Option<&'a CardModel>,
    geo: Geo,
    rows: Vec<Placed>,
    head: Head,
}

fn widest(facts: &[(usize, RowFacts<'_>)], kind: RowKind, base: f32, cx: &Ctx<'_>) -> f32 {
    let m = &cx.styles.meter;
    let w = facts
        .iter()
        .filter_map(|(_, f)| match (f, kind) {
            (RowFacts::Meter(r), RowKind::Meter) => Some(&r.meter),
            (RowFacts::Item(i), RowKind::Item) => i.meter.as_ref(),
            _ => None,
        })
        .map(|f| widget_meter::row::figure_width(f, cx))
        .fold(0.0f32, f32::max);
    base.max(w.ceil() + m.partial_tab_gap + cx.styles.table.partial_tab_w)
}

fn head_layout(model: &CardModel, body: Rect, state: &CardState, prior: Option<&Prior<'_>>, cx: &Ctx<'_>) -> Head {
    let st = &cx.styles.card;
    let spec = &model.spec.0;
    let left = (body.x0 + st.pad_x).min(body.x1);
    let right = (body.x1 - st.pad_x).max(left);
    let flag = crate::facts::flag_of(&model.head).filter(|_| right - left >= st.flag_column);
    let x0 = left + if flag.is_some() { st.flag_column } else { 0.0 };
    let n = spec.heroes.len();
    let avail = (right - x0).max(0.0);
    let per = if n == 0 { 1 } else { ((avail / st.hero_min_width).floor() as usize).clamp(1, n) };
    let column = avail / per as f32;
    let lines = n.div_ceil(per);
    let height = if n == 0 && flag.is_none() { 0.0 } else { (lines.max(1) as f32 * st.hero_height).max(st.flag_top + st.flag_h) };
    let before = prior.map(|p| &p.head);
    let flag_rect = Rect::from_size(left, st.flag_top, st.flag_w, st.flag_h);
    let (flag, flag_marks, flag_stamp) = match flag {
        Some(a) => {
            let kept = before.and_then(|b| b.flag.as_ref().filter(|(r, held)| *r == flag_rect && held == a).map(|_| (b.flag_marks.clone(), b.flag_stamp)));
            let (marks, stamp) = kept.unwrap_or_else(|| (draw::flag(flag_rect, a, cx), Stamp::fresh()));
            (Some((flag_rect, a.clone())), marks, stamp)
        }
        None => (None, Vec::new(), Stamp::fresh()),
    };
    let heroes = spec
        .heroes
        .iter()
        .enumerate()
        .map(|(k, h)| {
            let (line, slot) = (k / per, k % per);
            let x = (x0 + slot as f32 * column).round();
            let rect = Rect::new(x, line as f32 * st.hero_height, (x + column).round().min(right), (line + 1) as f32 * st.hero_height);
            let focused = (state.list.keyboard && matches!(&state.list.focus, Some(CardTarget::Hero(f)) if *f == h.key))
                || matches!(&state.list.pinned, Some(CardTarget::Hero(f)) if *f == h.key);
            let hovered = matches!(&state.list.hover, Some(CardTarget::Hero(f)) if *f == h.key);
            let then = crate::model::then_key(&h.key);
            let reused = prior.and_then(|p| {
                let b = p.head.heroes.iter().find(|b| b.key == h.key)?;
                let same = b.rect == rect && b.focused == focused && b.hovered == hovered && p.model.head.get(&h.key) == model.head.get(&h.key) && p.model.head.get(&then) == model.head.get(&then);
                same.then(|| (b.drawn.clone(), b.stamp))
            });
            let (drawn, stamp) = reused.unwrap_or_else(|| (draw::hero(&hero(spec, &model.head, h), rect, cx), Stamp::fresh()));
            PlacedHero { key: h.key.clone(), rect, focused, hovered, drawn, ids: Ids::hero(&h.key), stamp }
        })
        .collect();
    Head { height, flag, flag_marks, flag_stamp, heroes }
}

fn layout_from(model: &CardModel, next: Option<&CardModel>, state: &CardState, body: Rect, cx: &Ctx<'_>, previous: Option<Previous<'_, Card>>) -> CardLayout {
    let st = &cx.styles.card;
    let t = &model.rows;
    let prior = previous
        .filter(|p| p.body == body && p.model.spec == model.spec && p.model.rows.columns() == t.columns() && p.model.meters.rows.columns() == model.meters.rows.columns() && p.model.meters.spec == model.meters.spec)
        .map(|p| Prior { model: p.model, next: p.next, geo: p.layout.geo, rows: p.layout.visible, head: p.layout.head });
    let cols = Cols::of(t);
    let meter_cols = widget_meter::Cols::of(&model.meters.rows);
    let head = head_layout(model, body, state, prior.as_ref(), cx);
    let head_top = st.pad_top;
    let has_item = |c: Option<usize>| c.is_some_and(|c| (0..t.len()).any(|i| kind(t, &cols, i) == RowKind::Item && !matches!(t.cell(i, c), Cell::Empty)));
    let has_figure = has_item(cols.figure);
    let measured = measure_columns(model, &cols, has_figure, cx);
    let base_geo = Geo::of_measured(&model.spec.0, body, (has_figure, has_item(cols.meter)), (st.meter_figure, st.item_meter_figure), measured, cx);
    let mut tops = Vec::with_capacity(t.len());
    let mut y = head_top + head.height;
    for i in 0..t.len() {
        let h = height_of(t, &cols, i, kind(t, &cols, i), &model.spec.0, &base_geo, cx);
        tops.push((y, h));
        y += h;
    }
    let extent = y + st.pad_bottom;
    let viewport = body.height().max(0.0);
    let scroll = state.list.scroll.clamp(0.0, (extent - viewport).max(0.0));
    let first = tops.partition_point(|(top, h)| top + h <= scroll);
    let last = first + tops[first..].partition_point(|(top, _)| *top < scroll + viewport);

    let meters = Meters { model: &model.meters, cols: &meter_cols };
    let mut facts: Vec<(usize, RowFacts<'_>)> = (first..last).map(|i| (i, compose(t, &cols, i, &meters))).collect();
    let figures = (widest(&facts, RowKind::Meter, st.meter_figure, cx), widest(&facts, RowKind::Item, st.item_meter_figure, cx));
    let geo = Geo { meter_figure: figures.0, item_meter_figure: figures.1, ..base_geo };

    let next_cols = next.map(|n| widget_meter::Cols::of(&n.meters.rows));
    let next_meters = next.zip(next_cols.as_ref()).map(|(n, c)| Meters { model: &n.meters, cols: c });

    let (mut kept, before) = match prior {
        Some(p) if p.geo == geo && next.map(|n| n.meters.rows.columns()) == p.next.map(|n| n.meters.rows.columns()) => (p.rows, Some((p.model, p.next))),
        _ => (Vec::new(), None),
    };
    let mut visible = Vec::with_capacity(last - first);
    for (i, f) in &mut facts {
        let i = *i;
        let key = &t.rows()[i].key;
        let (top, height) = tops[i];
        let row_kind = kind(t, &cols, i);
        let focused = (state.list.keyboard && matches!(&state.list.focus, Some(CardTarget::Row(k)) if k == key))
            || matches!(&state.list.pinned, Some(CardTarget::Row(k)) if k == key);
        let hovered = matches!(&state.list.hover, Some(CardTarget::Row(k)) if k == key);
        let mk = meter_key(t, &cols, i);
        let reused = before.and_then(|(pm, pn)| {
            let j = kept.iter().position(|p| &p.key == key)?;
            let p = &kept[j];
            let was = at(&pm.rows, p.index, key)?;
            let pk = meter_key(&pm.rows, &cols, was.1);
            let meter_same = pk == mk && unchanged(meter_at(Some(model), mk), meter_at(Some(pm), pk), None) && unchanged(meter_at(next, mk), meter_at(pn, pk), None);
            let context = meter_same && p.height == height && p.kind == row_kind && p.focused == focused && p.hovered == hovered;
            (row_stamp((t, i), Some((was, p.stamp)), None, context) == p.stamp).then_some(j)
        });
        if let Some(j) = reused {
            let mut p = kept.swap_remove(j);
            p.top = top;
            p.index = i;
            visible.push(p);
            continue;
        }
        let later = next_meters.as_ref().and_then(|nm| {
            let k = mk?;
            let j = nm.model.rows.position(k)?;
            Some(widget_meter::compose(&nm.model.rows, nm.cols, &nm.model.spec.0, j))
        });
        let row = draw::row(f, later.as_ref(), &model.spec.0, &model.meters.spec.0, &geo, height, cx);
        let date = match f {
            RowFacts::Item(item) => item.date.and_then(|d| d.hour()),
            _ => None,
        };
        visible.push(Placed { index: i, key: key.clone(), kind: row_kind, top, height, focused, hovered, marks: row.marks, spoken: row.spoken, unshown: row.unshown, date, ids: Ids::row(key), stamp: Stamp::fresh() });
    }
    CardLayout { body, cols, meter_cols, geo, head, head_top, tops, viewport, extent, scroll, visible }
}

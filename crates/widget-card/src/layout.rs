use std::sync::Arc;

use scene_marks::{Key, Rect, Stamp};
use widget_core::date::format_day;
use widget_core::fit::sample_widest_with;
use widget_core::model::{Cell, RowKey, Table};
use widget_core::stamp::{At, at, row_stamp, unchanged};
use widget_core::ctx::FlagSet;
use widget_core::{Art, Ctx, Format, Icon, ListState, Previous, Rows};

use crate::draw::{self, HeroDrawn, Mark, Spoken};
use crate::facts::{Cols, Meters, RowFacts, cell, compose, hero, kind, look, profile_of, text_of, words};
use crate::family::Card;
use crate::model::{ArtShape, CardModel, CardSpec, HeroLook, ItemLook, RowKind};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum CardTarget {
    Hero(Arc<str>),
    Row(RowKey),
}

pub type CardState = Folding<CardTarget>;

#[derive(Clone, Debug, PartialEq)]
pub struct Folding<T> {
    pub list: ListState<T>,
    pub folded: Vec<RowKey>,
    pub(crate) expanded_folds: Option<Vec<RowKey>>,
}

impl<T> Default for Folding<T> {
    fn default() -> Self {
        Self { list: ListState::default(), folded: Vec::new(), expanded_folds: None }
    }
}

impl<T: Clone> Folding<T> {
    pub(crate) fn expand(&mut self, on: bool) -> bool {
        if self.expanded() == on {
            return false;
        }
        self.expanded_folds = on.then(Vec::new);
        true
    }

    pub(crate) fn expanded(&self) -> bool {
        self.expanded_folds.is_some()
    }

    pub(crate) fn folds(&self) -> &[RowKey] {
        self.expanded_folds.as_deref().unwrap_or(&self.folded)
    }

    pub(crate) fn is_folded(&self, key: &RowKey) -> bool {
        self.folds().contains(key)
    }

    pub(crate) fn toggle(&mut self, key: &RowKey) {
        let folds = self.expanded_folds.as_mut().unwrap_or(&mut self.folded);
        match folds.iter().position(|k| k == key) {
            Some(at) => {
                folds.remove(at);
            }
            None => folds.push(key.clone()),
        }
    }

    pub fn saved(&self) -> Vec<String> {
        let mut keys: Vec<String> = self.folded.iter().map(|k| k.as_str().to_owned()).collect();
        keys.sort_unstable();
        keys
    }

    pub fn with_saved(&self, folded: &[String]) -> Self {
        Self { folded: folded.iter().map(|k| RowKey::from(k.as_str())).collect(), ..self.clone() }
    }
}

pub use widget_core::Size;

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

pub(crate) fn head_slot() -> Key {
    Key::of(("card", "head"))
}

pub(crate) fn flag_group() -> Key {
    Key::of(("card", "flag"))
}

pub(crate) fn profile_group() -> Key {
    Key::of(("card", "profile"))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Geo {
    pub size: Size,
    pub x0: f32,
    pub x1: f32,
    pub item_height: f32,
    pub flag: bool,
    pub art: Option<(f32, f32)>,
    pub subs: bool,
    pub place: bool,
    pub date_w: f32,
    pub date_short: bool,
    pub figure_w: f32,
    pub state_w: f32,
    pub meter_w: f32,
    pub stacked: bool,
    pub gutter: (f32, f32),
    pub span: (f32, f32),
    pub meter_room: f32,
    pub meter_figure: f32,
    pub meter_widths: crate::meter::row::Widths,
    pub item_meter_figure: f32,
    pub tile_names: FlagSet,
    pub meter_names: FlagSet,
    pub notes: bool,
    pub cue: f32,
}

#[derive(Clone, Copy, Debug, Default)]
struct Measured {
    date: f32,
    short: f32,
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
    fn of(spec: &CardSpec, body: Rect, has: (bool, bool), drawn: (bool, bool), expanded: bool, measured: Measured, cx: &Ctx<'_>) -> Self {
        let st = &cx.styles.card;
        let size = Size::card(body, cx);
        let x0 = (body.x0 + st.pad_x).min(body.x1);
        let x1 = (body.x1 - st.pad_x).max(x0).min(x0 + st.row_max_width);
        let total = (x1 - x0).max(0.0);
        let open_icons = expanded && size.named() && drawn.1 && spec.art == Some(ArtShape::Icon);
        let item_height = match spec.art {
            Some(ArtShape::Icon) if open_icons => st.item_short_height + (st.art_square - st.art_icon).max(0.0),
            Some(ArtShape::Icon) => st.item_short_height,
            Some(ArtShape::Portrait) => st.item_tall_height,
            _ => st.item_height,
        };
        let flag = spec.flag && drawn.0;
        let art = spec.art.filter(|shape| drawn.1 && (size > Size::Tiny || *shape == ArtShape::Icon))
            .map(|shape| art_size(if open_icons { ArtShape::Square } else { shape }, cx));
        let lead = (if flag { st.item_flag_w + st.gap } else { 0.0 }) + art.map_or(0.0, |(w, _)| w + st.gap);
        let mut room = (total - lead - st.title_min).max(0.0);
        let mut take = |on: bool, desired: f32| {
            let desired = desired.ceil();
            if on && desired + st.gap <= room {
                room -= desired + st.gap;
                desired
            } else {
                0.0
            }
        };
        let state_w = take(spec.state && measured.state > 0.0, measured.state.min(st.state_width));
        let date_w = take(spec.date && measured.date > 0.0, measured.date.clamp(st.date_width, st.date_max_width));
        let date_short = date_w <= 0.0 && spec.date && measured.short > 0.0;
        let date_w = if date_short { take(true, measured.short) } else { date_w };
        let date_short = date_short && date_w > 0.0;
        let figure_w = take(has.0 && size > Size::Tiny && measured.figure > 0.0, measured.figure.min(st.figure_width));
        let stacked = size < Size::Wide;
        let meter_w = if has.1 && !stacked { take(true, st.item_meter_width + st.gap + st.item_meter_figure) } else { 0.0 };
        let gutter = (x0, if spec.gutter { (x0 + st.gutter_width).min(x1) } else { x0 });
        let span = (if spec.gutter { (x0 + st.gutter_width + st.gutter_gap).min(x1) } else { x0 }, x1);
        let lane_w = body.width().min(total + st.pad_x + st.pad_x);
        let meter_room = if spec.gutter { (lane_w - st.gutter_width - st.gutter_gap).max(0.0) } else { lane_w };
        Geo {
            size,
            x0,
            x1,
            item_height,
            flag,
            art,
            subs: size > Size::Tiny,
            place: spec.place && size > Size::Compressed,
            date_w,
            date_short,
            figure_w,
            state_w,
            meter_w,
            stacked,
            gutter,
            span,
            meter_room,
            meter_figure: st.meter_figure,
            meter_widths: crate::meter::row::Widths::default(),
            item_meter_figure: st.item_meter_figure,
            tile_names: FlagSet::Named,
            meter_names: FlagSet::Named,
            notes: expanded,
            cue: 0.0,
        }
    }


    pub(crate) fn tile_columns(&self, cx: &Ctx<'_>) -> usize {
        let st = &cx.styles.card;
        if self.size == Size::Tiny {
            return (((self.x1 - self.x0) / st.mark_width).floor() as usize).max(1);
        }
        (((self.x1 - self.x0) / st.tile_min_width).floor() as usize).max(1)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Slot {
    pub top: f32,
    pub height: f32,
    pub x0: f32,
    pub x1: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub index: usize,
    pub key: RowKey,
    pub kind: RowKind,
    pub slot: Slot,
    pub focused: bool,
    pub hovered: bool,
    pub folded: bool,
    pub ruled: bool,
    pub head: Option<Arc<str>>,
    pub undated: bool,
    pub marks: Vec<Mark>,
    pub spoken: Spoken,
    pub unshown: Vec<(&'static str, Arc<str>)>,
    pub said: widget_core::tooltip::Seen,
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
    pub playback: Option<(Rect, f32)>,
    pub flag: Option<(Rect, widget_core::Art)>,
    pub flag_marks: Vec<Mark>,
    pub flag_stamp: Stamp,
    pub profile: Option<(Rect, HeroDrawn)>,
    pub profile_stamp: Stamp,
    pub heroes: Vec<PlacedHero>,
}

#[derive(Clone, Debug)]
pub struct CardLayout {
    pub body: Rect,
    pub cols: Cols,
    pub meter_cols: crate::meter::Cols,
    pub geo: Geo,
    pub head: Head,
    pub head_top: f32,
    pub tops: Vec<Slot>,
    pub bands: Vec<f32>,
    pub viewport: f32,
    pub window: f32,
    pub extent: f32,
    pub scroll: f32,
    pub visible: Vec<Placed>,
    pub folding: bool,
    pub natural: widget_core::natural::Natural,
}

impl CardLayout {
    pub fn content_top(&self) -> f32 {
        self.body.y0 - self.scroll
    }

    pub fn row_rect(&self, i: usize) -> Rect {
        let s = self.tops.get(i).copied().unwrap_or_default();
        let y = self.content_top() + s.top;
        Rect::new(s.x0, y, s.x1, y + s.height)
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
                (self.layout.tops.get(i).is_some_and(|s| s.height > 0.0)).then_some(self.heroes() + i)
            }
        }
    }

    fn is_heading(&self, index: usize) -> bool {
        index.checked_sub(self.heroes()).is_some_and(|i| self.layout.tops.get(i).is_none_or(|s| s.height <= 0.0))
    }

    fn span(&self, index: usize) -> (f32, f32) {
        match index.checked_sub(self.heroes()) {
            None => {
                let key = &self.model.spec.0.heroes[index].key;
                self.layout.head.heroes.iter().find(|h| &h.key == key).map_or((self.layout.head_top, self.layout.head.height), |h| (self.layout.head_top + h.rect.y0, h.rect.height()))
            }
            Some(i) => self.layout.tops.get(i).map(|s| (s.top, s.height)).unwrap_or_default(),
        }
    }

    fn name(&self, index: usize) -> &str {
        match index.checked_sub(self.heroes()) {
            None => &self.model.spec.0.heroes[index].label,
            Some(i) => {
                let c = match kind(&self.model.rows, &self.layout.cols, i) {
                    RowKind::Item | RowKind::Section => self.layout.cols.title,
                    _ => self.layout.cols.gutter,
                };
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

    fn band(&self, y: f32) -> (f32, f32) {
        let bands = &self.layout.bands;
        widget_core::list::band_of(bands.len(), |i| bands[i], self.layout.extent, y)
    }
}

fn meter_key<'a>(t: &'a Table, cols: &Cols, i: usize) -> Option<&'a RowKey> {
    cell(t, i, cols.meter).key()
}

fn meter_at<'a>(m: Option<&'a CardModel>, key: Option<&RowKey>) -> Option<At<'a, Cell>> {
    let (m, k) = (m?, key?);
    m.meters.rows.position(k).map(|j| (&m.meters.rows, j))
}

fn plain_item(t: &Table, cols: &Cols, i: usize) -> bool {
    kind(t, cols, i) == RowKind::Item && look(t, cols, i) == ItemLook::Row
}

fn shared_dates(t: &Table, cols: &Cols, figure_heads: &[Option<Arc<str>>]) -> (Vec<Option<Arc<str>>>, Vec<bool>, Vec<bool>) {
    let mut heads = vec![None; t.len()];
    let (mut undated, mut unfigured) = (vec![false; t.len()], vec![false; t.len()]);
    let shared = |said: &[Option<String>]| match said {
        [Some(first), rest @ ..] if !rest.is_empty() && rest.iter().all(|other| other.as_ref() == Some(first)) => Some(first.clone()),
        _ => None,
    };
    let mut start = 0;
    while start < t.len() {
        let end = (start + 1..t.len()).find(|&j| kind(t, cols, j) == RowKind::Section).unwrap_or(t.len());
        if kind(t, cols, start) == RowKind::Section {
            let items: Vec<usize> = (start + 1..end).filter(|&j| kind(t, cols, j) == RowKind::Item).collect();
            let day = cols.date.and_then(|date| {
                let days: Vec<Option<String>> = items.iter().map(|&j| t.cell(j, date).int().and_then(|h| i32::try_from(h).ok()).map(format_day)).collect();
                shared(&days).map(|day| format!("{} {day}", t.columns()[date].label))
            });
            let figure = figure_heads.get(start).cloned().flatten().zip(cols.figure).and_then(|(_, _)| {
                let said: Vec<Option<String>> = items.iter().map(|&j| crate::facts::figure_shown(t, cols, j, false).map(|f| f.drawn)).collect();
                shared(&said)
            });
            if let Some(day) = &day {
                items.iter().for_each(|&j| undated[j] = true);
                heads[start] = Some(Arc::from(day.as_str()));
            }
            if let Some(figure) = figure {
                items.iter().for_each(|&j| unfigured[j] = true);
                heads[start] = Some(Arc::from(figure.as_str()));
            }
        }
        start = end;
    }
    (heads, undated, unfigured)
}

fn measure_columns(model: &CardModel, cols: &Cols, heads: &[Option<Arc<str>>], undated: &[bool], has_figure: bool, cx: &Ctx<'_>) -> Measured {
    let t = &model.rows;
    let st = &cx.styles.card;
    let spec = &model.spec.0;
    let sample = cx.styles.frame.label_sample_count as usize;
    let items: Vec<usize> = (0..t.len()).filter(|&i| plain_item(t, cols, i)).collect();
    if items.is_empty() {
        return Measured::default();
    }
    let date_style = cx.ty(st.date_font);
    let dated: Vec<usize> = items.iter().copied().filter(|&i| !undated.get(i).copied().unwrap_or(false)).collect();
    let short = if spec.date {
        sample_widest_with(
            &dated,
            sample,
            |&i| match cell(t, i, cols.date) {
                Cell::Int(_) => 1,
                Cell::Text(tv) => words(tv).map_or(1, str::len),
                _ => 0,
            },
            |&i| match cell(t, i, cols.date) {
                Cell::Int(h) => i32::try_from(*h).ok().map_or(0.0, |h| cx.text.width(&crate::facts::DateFact::Hour(h).short().drawn, &date_style)),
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
    let date = if spec.date {
        sample_widest_with(
            &dated,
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
    let figure = if has_figure {
        let fig_style = cx.ty(st.figure_font);
        sample_widest_with(
            &items,
            sample,
            |&i| cell(t, i, cols.figure).text().map_or(0, |tv| words(tv).map_or(1, str::len)),
            |&i| {
                cell(t, i, cols.figure).text().map_or(0.0, |_| {
                    let Some(f) = crate::facts::figure_shown(t, &cols, i, heads.get(i).cloned().flatten().is_some()) else { return 0.0 };
                    if f.look.is_missing() { 0.0 } else { cx.text.width(&f.drawn, &fig_style) }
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
                    lead + cx.text.width(&f.drawn, &state_style)
                })
            },
        )
    } else {
        0.0
    };
    Measured { date, short, figure, state }
}

struct ItemShape {
    head: f32,
    below: f32,
    two: bool,
    stacked: bool,
    wrapped: bool,
}

fn item_shape(model: &CardModel, cols: &Cols, i: usize, geo: &Geo, cx: &Ctx<'_>) -> ItemShape {
    let st = &cx.styles.card;
    let t = &model.rows;
    let has_sub = geo.subs && (!matches!(cell(t, i, cols.sub), Cell::Empty) || !matches!(cell(t, i, cols.sub_art), Cell::Empty) || (geo.place && !matches!(cell(t, i, cols.place), Cell::Empty)));
    let has_meter = meter_at(Some(model), meter_key(t, cols, i)).is_some();
    let width = draw::title_width(geo, has_meter, cx);
    let wrapped = geo.size > Size::Compressed && cell(t, i, cols.title).text().is_some_and(|tv| draw::wrapped_title_lines(&text_of(tv, "Name"), st.title_font, width, cx).is_some());
    let stacked = has_meter && geo.stacked;
    let base = if stacked { st.item_stacked_height } else { geo.item_height };
    let lift = if stacked { st.title_up + st.title_up } else { 0.0 };
    let head = match (wrapped, has_sub) {
        (true, true) => base.max(st.item_wrapped_sub_height + lift),
        (true, false) => base.max(st.item_wrapped_height + lift),
        (false, true) => base.max(st.item_height),
        (false, false) => base,
    };
    let note = cell(t, i, cols.tip).text().filter(|_| geo.notes).map_or(0.0, |tv| draw::note_height(&text_of(tv, "Description"), width, cx));
    let alone = !(geo.place && !matches!(cell(t, i, cols.place), Cell::Empty));
    let room = draw::sub_room(geo, has_meter, !matches!(cell(t, i, cols.sub_art), Cell::Empty), cx);
    let sub = cell(t, i, cols.sub).text().filter(|_| geo.notes && has_sub && alone).and_then(|tv| draw::wrapped_sub_lines(&text_of(tv, "Detail"), room, cx));
    let more = sub.map_or(0.0, |lines| (lines.len() - 1) as f32 * cx.ty(st.sub_font).line_height);
    ItemShape { head, below: note + more, two: has_sub, stacked, wrapped }
}

fn item_height(model: &CardModel, cols: &Cols, i: usize, geo: &Geo, cx: &Ctx<'_>) -> f32 {
    let shape = item_shape(model, cols, i, geo, cx);
    shape.head + shape.below
}

fn opening_lift(model: &CardModel, cols: &Cols, tops: &[Slot], start: f32, geo: &Geo, cx: &Ctx<'_>) -> f32 {
    let t = &model.rows;
    let Some(i) = (0..t.len()).find(|&i| tops[i].height > 0.0) else { return 0.0 };
    if tops[i].top > start || kind(t, cols, i) != RowKind::Item {
        return 0.0;
    }
    let line = match look(t, cols, i) {
        ItemLook::Row => row_line(model, cols, i, geo, cx),
        ItemLook::Lead => Some(lead_line(model, cols, i, tops[i].height, geo, cx)),
        _ => None,
    };
    line.map_or(0.0, |line| (start + line - cx.styles.frame.first_line_y).max(0.0))
}

fn lead_line(model: &CardModel, cols: &Cols, i: usize, height: f32, geo: &Geo, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.card;
    let t = &model.rows;
    let bar = st.lead_bar_gap + draw::lead_bar(geo, cx);
    let mid = st.lead_pad_top + f32::midpoint(height - st.lead_pad_top - st.lead_pad_bottom - bar, 0.0);
    let under = !matches!(cell(t, i, cols.sub), Cell::Empty) || !matches!(cell(t, i, cols.state), Cell::Empty);
    if under { mid - f32::midpoint(cx.ty(st.sub_font).line_height, 0.0) } else { mid }
}

fn row_line(model: &CardModel, cols: &Cols, i: usize, geo: &Geo, cx: &Ctx<'_>) -> Option<f32> {
    let st = &cx.styles.card;
    let shape = item_shape(model, cols, i, geo, cx);
    if shape.wrapped {
        return None;
    }
    let mid = f32::midpoint(shape.head, 0.0) - if shape.stacked { st.title_up } else { 0.0 };
    Some(if shape.two { mid - st.title_up } else { mid })
}

pub(crate) fn lead_art(geo: &Geo, has_art: bool, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.card;
    match geo.size {
        Size::Tiny => st.lead_art_tiny,
        Size::Medium | Size::Wide if geo.notes && has_art => st.lead_art_open,
        _ => st.lead_art,
    }
}

fn lead_height(geo: &Geo, has_art: bool, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.card;
    let art = lead_art(geo, has_art, cx);
    let lines = cx.ty(st.lead_font).line_height + cx.ty(st.sub_font).line_height;
    (st.lead_pad_top + lines.max(art) + st.lead_bar_gap + draw::lead_bar(geo, cx) + st.lead_pad_bottom).ceil()
}

struct Prior<'a> {
    model: &'a CardModel,
    next: Option<&'a CardModel>,
    geo: Geo,
    rows: Vec<Placed>,
    head: Head,
}

fn widest(facts: &[(usize, RowFacts<'_>)], kind: RowKind, base: f32, cx: &Ctx<'_>) -> f32 {
    let w = facts
        .iter()
        .filter_map(|(_, f)| match (f, kind) {
            (RowFacts::Meter(r), RowKind::Meter) => Some(&r.meter),
            (RowFacts::Item(i), RowKind::Item) => i.meter.as_ref(),
            _ => None,
        })
        .map(|f| crate::meter::row::figure_width(f, cx))
        .fold(0.0f32, f32::max);
    base.max(w.ceil())
}

struct HeadParts {
    height: f32,
    profile: Option<Rect>,
    meter: Option<Rect>,
    heroes: Vec<Rect>,
    narrow: bool,
    portrait: (f32, f32),
}

pub(crate) fn narrow_profile(body: Rect, cx: &Ctx<'_>) -> bool {
    body.width() + cx.styles.frame.body_pad_x + cx.styles.frame.body_pad_x < cx.styles.card.profile_narrow_below
}


fn hero_width(model: &CardModel, h: &crate::model::Hero, size: Size, cx: &Ctx<'_>) -> (f32, f32) {
    let st = &cx.styles.card;
    match h.look {
        HeroLook::Badge => match size {
            Size::Tiny => (st.badge_tiny_w, st.badge_tiny_h),
            Size::Compressed => (st.badge_compressed_w, st.badge_compressed_h),
            _ => (st.badge_w, st.badge_h),
        },
        HeroLook::Skill => {
            let facts = hero(&model.spec.0, &model.head, h);
            let (aw, ah) = if size == Size::Tiny { (st.skill_art_tiny_w, st.skill_art_tiny_h) } else { (st.skill_art_w, st.skill_art_h) };
            let number = cx.text.width(&facts.value.text().drawn, &cx.ty(st.skill_font)).ceil();
            (aw + st.skill_number_gap + number, ah.max(cx.ty(st.skill_font).line_height))
        }
        HeroLook::Figure => (st.hero_min_width, st.hero_height),
        HeroLook::Reading(_) => (st.hero_min_width, st.section_height),
    }
}

fn profile_parts(model: &CardModel, body: Rect, width: f32, cx: &Ctx<'_>) -> HeadParts {
    let st = &cx.styles.card;
    let size = Size::card(body, cx);
    let left = (body.x0 + st.pad_x).min(body.x1);
    let right = (body.x1 - st.pad_x).max(left).min(left + width);
    let profiled = profile_of(&model.head);
    let has_meter = profiled.as_ref().is_some_and(|p| p.meter.is_some());
    let heroes = &model.spec.0.heroes;
    let badge = heroes.iter().position(|h| h.look == HeroLook::Badge);
    let sizes: Vec<(f32, f32)> = heroes.iter().map(|h| hero_width(model, h, size, cx)).collect();
    let skills: Vec<usize> = (0..heroes.len()).filter(|&k| heroes[k].look != HeroLook::Badge).collect();
    let skills_w: f32 = skills.iter().map(|&k| sizes[k].0).sum::<f32>() + st.skill_gap * skills.len().saturating_sub(1) as f32;
    let battles_w = profiled.as_ref().and_then(|p| p.line).map_or(0.0, |line| draw::battles_width(line, cx));
    let line_h = cx.ty(st.battle_font).line_height;
    let block_w = skills_w.max(battles_w).max(if has_meter { st.profile_meter_min_width } else { 0.0 });
    let skill_h = skills.iter().map(|&k| sizes[k].1).fold(0.0f32, f32::max);
    let block_h = skill_h + st.profile_row_gap + line_h;
    let meter_h = if has_meter { st.profile_row_gap + line_h } else { 0.0 };
    let badge_size = badge.map_or((0.0, 0.0), |k| sizes[k]);
    let beside = right - block_w - st.profile_gap - badge.map_or(0.0, |_| badge_size.0 + st.profile_gap);
    let named = profiled.as_ref().map_or(0.0, |p| {
        let name = text_of(p.name, "Name");
        cx.text.width(&name.drawn, &cx.ty(st.profile_font))
    });
    let narrow = narrow_profile(body, cx) || beside - (left + st.portrait_w + st.profile_gap) < named;
    let (pw, ph) = match size {
        Size::Tiny => (st.portrait_tiny_w, st.portrait_tiny_h),
        _ if narrow => (st.portrait_compressed_w, st.portrait_compressed_h),
        _ => (st.portrait_w, st.portrait_h),
    };
    let top = st.profile_pad_top;
    let mut rects = vec![Rect::default(); heroes.len()];
    let place_skills = |rects: &mut Vec<Rect>, x0: f32, sy: f32| {
        let mut x = x0;
        for &k in &skills {
            rects[k] = Rect::from_size(x, sy + f32::midpoint(skill_h, -sizes[k].1).round(), sizes[k].0, sizes[k].1);
            x += sizes[k].0 + st.skill_gap;
        }
    };
    let (profile, meter, height) = if narrow {
        let row_top = top + ph + st.profile_row_gap;
        let row_h = badge_size.1.max(block_h);
        let mut x = left;
        if let Some(k) = badge {
            rects[k] = Rect::from_size(x, row_top + f32::midpoint(row_h, -badge_size.1).round(), badge_size.0, badge_size.1);
            x += badge_size.0 + st.profile_gap;
        }
        place_skills(&mut rects, x, row_top + f32::midpoint(row_h, -block_h).round());
        let meter_top = row_top + row_h + st.profile_row_gap;
        let meter = has_meter.then(|| Rect::new(left, meter_top, right, meter_top + line_h));
        let bottom = if has_meter { meter_top + line_h } else { row_top + row_h };
        (Rect::new(left, top, right, top + ph), meter, bottom + st.profile_pad_bottom)
    } else {
        let row_h = ph.max(badge_size.1).max(block_h + meter_h);
        let sy = top + f32::midpoint(row_h, -(block_h + meter_h)).round();
        place_skills(&mut rects, right - skills_w, sy);
        let meter_top = sy + block_h + st.profile_row_gap;
        let meter = has_meter.then(|| Rect::new(right - block_w, meter_top, right, meter_top + line_h));
        let mut name_right = right - block_w - st.profile_gap;
        if let Some(k) = badge {
            let bx = name_right - badge_size.0;
            rects[k] = Rect::from_size(bx, top + f32::midpoint(row_h, -badge_size.1).round(), badge_size.0, badge_size.1);
            name_right = bx - st.profile_gap;
        }
        (Rect::new(left, top, name_right.max(left + pw), top + row_h), meter, top + row_h + st.profile_pad_bottom)
    };
    HeadParts { height: height.ceil(), profile: Some(profile), meter, heroes: rects, narrow, portrait: (pw, ph) }
}

pub(crate) fn battles_origin(model: &CardModel, parts_heroes: &[Rect], narrow: bool, cx: &Ctx<'_>) -> Option<(f32, f32)> {
    let st = &cx.styles.card;
    let skills: Vec<&Rect> = model.spec.0.heroes.iter().zip(parts_heroes).filter(|(h, _)| h.look == HeroLook::Skill).map(|(_, r)| r).collect();
    let left = skills.iter().map(|r| r.x0).fold(f32::MAX, f32::min);
    let battles_w = profile_of(&model.head).and_then(|p| p.line).map_or(0.0, |line| draw::battles_width(line, cx));
    let end = skills.iter().map(|r| r.x1).fold(f32::MIN, f32::max);
    let right = if narrow { end.max(left + battles_w) } else { end };
    let bottom = skills.iter().map(|r| r.y1).fold(f32::MIN, f32::max);
    (!skills.is_empty()).then(|| (right, bottom + st.profile_row_gap + f32::midpoint(cx.ty(st.battle_font).line_height, 0.0)))
}

fn playing_share(model: &CardModel) -> Option<f32> {
    let spec = &model.spec.0;
    let [total, playing, paused, ..] = spec.heroes.as_slice() else { return None };
    if playing.look != HeroLook::Reading(Icon::Play) || paused.look != HeroLook::Reading(Icon::Pause) {
        return None;
    }
    let seconds = |h: &crate::model::Hero| {
        if h.format != Format::ClockSeconds {
            return None;
        }
        hero(spec, &model.head, h).value.value().exact().map(|value| value.approx_f64()).filter(|&n| n >= 0.0)
    };
    let (total, playing, paused) = (seconds(total)?, seconds(playing)?, seconds(paused)?);
    (total > 0.0 && playing + paused > 0.0).then(|| (playing / (playing + paused)) as f32)
}

fn head_layout(model: &CardModel, next: Option<&CardModel>, body: Rect, state: &CardState, column: Option<f32>, prior: Option<&Prior<'_>>, cx: &Ctx<'_>) -> Head {
    let st = &cx.styles.card;
    let spec = &model.spec.0;
    let left = (body.x0 + st.pad_x).min(body.x1);
    let right = (body.x1 - st.pad_x).max(left).min(left + st.row_max_width);
    let profiled = profile_of(&model.head);
    let before = prior.map(|p| &p.head);
    let mut playback = None;
    let parts = if profiled.is_some() {
        let width = column.filter(|_| state.expanded()).map_or(st.row_max_width, |w| w + st.column_gap + w);
        profile_parts(model, body, width, cx)
    } else if let Some((first, readings)) = spec.heroes.split_first()
        && matches!(first.look, HeroLook::Figure) && !readings.is_empty() && readings.iter().all(|h| matches!(h.look, HeroLook::Reading(_)))
    {
        let count = readings.len();
        let width = right - left;
        let mut primary = st.hero_figure_y + f32::midpoint(cx.ty(st.hero_font).line_height, 0.0) + st.hero_gap;
        if width > 0.0 && let Some(share) = playing_share(model) {
            let y = if state.expanded() { primary } else { primary - f32::midpoint(st.hero_gap, st.lead_bar_height) };
            let track = Rect::from_size(left, y, width, st.lead_bar_height);
            playback = Some((track, share));
            if state.expanded() {
                primary = track.y1 + st.hero_gap;
            }
        }
        let font = if state.expanded() { st.lead_figure_font } else { cx.styles.table.figure_font };
        let minimum = readings.iter().map(|h| {
            let value = hero(spec, &model.head, h);
            let icon = if state.expanded() { st.chevron_size + st.gap } else { 0.0 };
            let label = icon + cx.text.width(value.label, &cx.ty(st.label_font));
            let number = cx.text.width(&value.value.text().drawn, &cx.ty(font));
            label.max(number) + st.gap
        }).fold(1.0, f32::max);
        let columns = ((width / minimum).floor() as usize).clamp(1, count);
        let row = cx.ty(st.label_font).line_height + cx.ty(font).line_height + st.gap;
        let height = primary + row * count.div_ceil(columns) as f32;
        let mut heroes = vec![Rect::from_size(left, 0.0, width, primary)];
        for i in 0..count {
            let w = width / columns as f32;
            heroes.push(Rect::from_size(left + (i % columns) as f32 * w, primary + (i / columns) as f32 * row, w, row));
        }
        HeadParts { height, profile: None, meter: None, heroes, narrow: false, portrait: (0.0, 0.0) }
    } else {
        let flag = crate::facts::flag_of(&model.head).filter(|_| right - left >= st.flag_column);
        let x0 = left + if flag.is_some() { st.flag_column } else { 0.0 };
        let n = spec.heroes.len();
        let avail = (right - x0).max(0.0);
        let per = if n == 0 { 1 } else { ((avail / st.hero_min_width).floor() as usize).clamp(1, n) };
        let rows = st.hero_rows_count as usize;
        let split = model.rows.is_empty() && n >= st.hero_split_least_count as usize && n.is_multiple_of(rows) && per >= n / rows && body.height() - st.pad_top >= st.hero_height * rows as f32;
        let per = if split { n / rows } else { per };
        let column = avail / per as f32;
        let lines = n.div_ceil(per);
        let height = if n == 0 && flag.is_none() { 0.0 } else { (lines.max(1) as f32 * st.hero_height).max(st.flag_top + st.flag_h) };
        let heroes = (0..n)
            .map(|k| {
                let (line, slot) = (k / per, k % per);
                let x = (x0 + slot as f32 * column).round();
                Rect::new(x, line as f32 * st.hero_height, (x + column).round().min(right), (line + 1) as f32 * st.hero_height)
            })
            .collect();
        HeadParts { height, profile: None, meter: None, heroes, narrow: false, portrait: (0.0, 0.0) }
    };
    let flag = crate::facts::flag_of(&model.head).filter(|_| profiled.is_none() && right - left >= st.flag_column);
    let flag_rect = Rect::from_size(left, st.flag_top, st.flag_w, st.flag_h);
    let (flag, flag_marks, flag_stamp) = match flag {
        Some(a) => {
            let kept = before.and_then(|b| b.flag.as_ref().filter(|(r, held)| *r == flag_rect && held == a).map(|_| (b.flag_marks.clone(), b.flag_stamp)));
            let (marks, stamp) = kept.unwrap_or_else(|| (draw::flag(flag_rect, a, cx), Stamp::fresh()));
            (Some((flag_rect, a.clone())), marks, stamp)
        }
        None => (None, Vec::new(), Stamp::fresh()),
    };
    let (profile, profile_stamp) = match (profiled, parts.profile) {
        (Some(p), Some(rect)) => {
            let battles = battles_origin(model, &parts.heroes, parts.narrow, cx);
            let mut drawn = draw::profile(&p, rect, battles, parts.portrait, Size::card(body, cx), cx);
            if let (Some(span), Some(key)) = (parts.meter, p.meter) {
                drawn.marks.extend(draw::profile_meter(model, next, key, (span, state.expanded()), cx));
            }
            (Some((rect, drawn)), Stamp::fresh())
        }
        _ => (None, Stamp::fresh()),
    };
    let size = Size::card(body, cx);
    let heroes = spec
        .heroes
        .iter()
        .zip(parts.heroes)
        .map(|(h, rect)| {
            let focused = state.list.keyboard && matches!(&state.list.focus, Some(CardTarget::Hero(f)) if *f == h.key);
            let hovered = matches!(&state.list.hover, Some(CardTarget::Hero(f)) if *f == h.key);
            let then = crate::model::then_key(&h.key);
            let reused = prior.and_then(|p| {
                let b = p.head.heroes.iter().find(|b| b.key == h.key)?;
                let same = b.rect == rect && b.focused == focused && b.hovered == hovered && p.model.head.get(&h.key) == model.head.get(&h.key) && p.model.head.get(&then) == model.head.get(&then);
                same.then(|| (b.drawn.clone(), b.stamp))
            });
            let (drawn, stamp) = reused.unwrap_or_else(|| (draw::hero(&hero(spec, &model.head, h), rect, size, state.expanded(), cx), Stamp::fresh()));
            PlacedHero { key: h.key.clone(), rect, focused, hovered, drawn, ids: Ids::hero(&h.key), stamp }
        })
        .collect();
    Head { height: parts.height, playback, flag, flag_marks, flag_stamp, profile, profile_stamp, heroes }
}

fn tile_names(model: &CardModel, cols: &Cols, geo: &Geo, tops: &[Slot], meters: &Meters<'_>, cx: &Ctx<'_>) -> FlagSet {
    let st = &cx.styles.card;
    let t = &model.rows;
    let marked = |i: usize| look(t, cols, i) == ItemLook::Mark || geo.size == Size::Tiny;
    let tiles = (0..t.len()).filter(|&i| kind(t, cols, i) == RowKind::Item && look(t, cols, i).tiled() && !marked(i));
    let flagged: Vec<(String, f32)> = tiles
        .filter_map(|i| match compose(t, cols, i, meters) {
            RowFacts::Item(it) if it.flag.is_some_and(Art::is_flag) => Some((text_of(it.title, "Name").drawn, tops[i].x1 - tops[i].x0 - st.item_flag_w - st.tile_gap - st.tile_gap)),
            _ => None,
        })
        .collect();
    cx.flag_set(flagged.iter().map(|(n, room)| (n.as_str(), *room)), st.list_font)
}

fn meter_names(model: &CardModel, cols: &Cols, geo: &Geo, tops: &[Slot], meters: &Meters<'_>, cx: &Ctx<'_>) -> FlagSet {
    let t = &model.rows;
    let named = (0..t.len()).filter(|&i| kind(t, cols, i) == RowKind::Meter).filter_map(|i| match compose(t, cols, i, meters) {
        RowFacts::Meter(r) => {
            let columns = draw::meter_columns(&r.meter, &model.meters.spec.0, geo, tops[i].height, cx);
            crate::meter::row::flagged_name(&r.meter).map(|n| crate::meter::row::name_room(n, columns.name, cx))
        }
        _ => None,
    });
    crate::meter::row::names_fit(named, cx)
}

fn slots(model: &CardModel, cols: &Cols, state: &CardState, geo: &Geo, start: f32, cx: &Ctx<'_>) -> (Vec<Slot>, f32) {
    let st = &cx.styles.card;
    let t = &model.rows;
    let mut tops = Vec::with_capacity(t.len());
    let mut y = start;
    let mut folded = false;
    let sole = sole_section(model, cols);
    let per = geo.tile_columns(cx);
    let mut tile: Option<(usize, f32)> = None;
    let column = (geo.x1 - geo.x0) / per as f32;
    let close = |tile: &mut Option<(usize, f32)>, y: &mut f32| {
        if let Some((_, h)) = tile.take() {
            *y += h;
        }
    };
    for i in 0..t.len() {
        let row_kind = kind(t, cols, i);
        if row_kind == RowKind::Section {
            close(&mut tile, &mut y);
            folded = sole.is_none() && state.is_folded(&t.rows()[i].key);
            let first = !state.expanded() && y == start && tops.iter().all(|slot: &Slot| slot.height <= 0.0);
            let height = match (sole == Some(i), first) {
                (true, _) => 0.0,
                (false, true) => st.section_height - st.section_gap,
                (false, false) => st.section_height,
            };
            tops.push(Slot { top: y, height, x0: geo.x0, x1: geo.x1 });
            y += height;
            continue;
        }
        if folded {
            tops.push(Slot { top: y, height: 0.0, x0: geo.x0, x1: geo.x1 });
            continue;
        }
        let item_look = if row_kind == RowKind::Item { look(t, cols, i) } else { ItemLook::Row };
        if item_look.tiled() {
            let (wide, h) = if geo.size == Size::Tiny || item_look == ItemLook::Mark { (st.mark_width, st.mark_height) } else { (column, st.tile_height) };
            let n = match tile {
                Some((n, _)) if (item_look == ItemLook::Mark || n < per) && (geo.x0 + (n as f32 + 1.0) * wide) <= geo.x1 + cx.hairline() => n,
                _ => {
                    close(&mut tile, &mut y);
                    0
                }
            };
            let x0 = (geo.x0 + n as f32 * wide).round();
            tops.push(Slot { top: y, height: h, x0, x1: (x0 + wide).round().min(geo.x1) });
            tile = Some((n + 1, tile.map_or(h, |(_, held)| held.max(h))));
            continue;
        }
        close(&mut tile, &mut y);
        let h = match (row_kind, item_look) {
            (RowKind::Item, ItemLook::Lead) => lead_height(geo, cell(t, i, cols.art).art().is_some(), cx),
            (RowKind::Item, _) => item_height(model, cols, i, geo, cx),
            (RowKind::List | RowKind::Meter, _) => st.meter_height,
            (RowKind::Section, _) => st.section_height,
        };
        tops.push(Slot { top: y, height: h, x0: geo.x0, x1: geo.x1 });
        y += h;
    }
    close(&mut tile, &mut y);
    (tops, y)
}

pub(crate) fn sole_section(model: &CardModel, cols: &Cols) -> Option<usize> {
    let t = &model.rows;
    let headless = model.spec.0.heroes.is_empty() && crate::facts::flag_of(&model.head).is_none() && profile_of(&model.head).is_none();
    let mut sections = (0..t.len()).filter(|&i| kind(t, cols, i) == RowKind::Section);
    let first = sections.next().filter(|&i| i == 0 && headless)?;
    sections.next().is_none().then_some(first)
}

fn two_column_width(model: &CardModel, cols: &Cols, body: Rect, cx: &Ctx<'_>) -> Option<f32> {
    let st = &cx.styles.card;
    let t = &model.rows;
    let inner = body.width() - st.pad_x - st.pad_x;
    let sections = (0..t.len()).filter(|&i| kind(t, cols, i) == RowKind::Section).count();
    let plain = (0..t.len()).all(|i| matches!(kind(t, cols, i), RowKind::Section | RowKind::Item));
    (plain && sections > 1 && inner >= st.two_column_min + st.two_column_min + st.column_gap).then(|| f32::midpoint(inner - st.column_gap, 0.0).floor().min(st.row_max_width))
}

fn into_columns(tops: &mut [Slot], t: &Table, cols: &Cols, end: f32, shift: f32) -> f32 {
    let sections: Vec<usize> = (0..t.len()).filter(|&i| kind(t, cols, i) == RowKind::Section).collect();
    let Some(&first) = sections.first() else { return end };
    let start = tops[first].top;
    let taller = |at: usize| (tops[at].top - start).max(end - tops[at].top);
    let Some(split) = sections[1..].iter().copied().min_by(|&a, &b| taller(a).total_cmp(&taller(b))) else { return end };
    let (lift, right) = (tops[split].top - start, end - tops[split].top);
    for slot in &mut tops[split..] {
        slot.top -= lift;
        slot.x0 += shift;
        slot.x1 += shift;
    }
    start + lift.max(right)
}

pub fn layout(model: &CardModel, next: Option<&CardModel>, state: &CardState, body: Rect, cx: &Ctx<'_>, previous: Option<Previous<'_, Card>>) -> CardLayout {
    let st = &cx.styles.card;
    let t = &model.rows;
    let folding = previous.as_ref().is_some_and(|p| p.state.folds() != state.folds());
    let prior = previous
        .filter(|p| p.body == body && p.state.expanded() == state.expanded() && p.model.spec == model.spec && p.model.rows.columns() == t.columns() && p.model.meters.rows.columns() == model.meters.rows.columns() && p.model.meters.spec == model.meters.spec)
        .map(|p| Prior { model: p.model, next: p.next, geo: p.layout.geo, rows: p.layout.visible, head: p.layout.head });
    let cols = Cols::of(t);
    let meter_cols = crate::meter::Cols::of(&model.meters.rows);
    let column = two_column_width(model, &cols, body, cx);
    let head = head_layout(model, next, body, state, column, prior.as_ref(), cx);
    let summary = state.expanded() && t.is_empty() && head.profile.is_none() && head.flag.is_none();
    let head_top = if summary { st.hero_gap } else { st.pad_top };
    let has_item = |c: Option<usize>| c.is_some_and(|c| (0..t.len()).any(|i| plain_item(t, &cols, i) && !matches!(t.cell(i, c), Cell::Empty)));
    let has_figure = has_item(cols.figure);
    let heads = crate::facts::figure_heads(t, &cols);
    let (dated_heads, undated, unfigured) = shared_dates(t, &cols, &heads);
    let measured = measure_columns(model, &cols, &heads, &undated, has_figure, cx);
    let geo_body = column.map_or(body, |w| Rect::new(body.x0, body.y0, body.x0 + st.pad_x + w + st.pad_x, body.y1));
    let acting = cols.detail.is_some_and(|c| (0..t.len()).any(|i| plain_item(t, &cols, i) && t.cell(i, c).text().and_then(|v| v.text()).is_some_and(|d| cx.offers(d.as_str()))));
    let cue = if acting { widget_core::paint::drill_cue_width(cx) } else { 0.0 };
    let base_geo = Geo { cue, ..Geo::of(&model.spec.0, geo_body, (has_figure, has_item(cols.meter)), (has_item(cols.flag), has_item(cols.art)), state.expanded(), measured, cx) };
    let start = head_top + head.height;
    let (mut tops, end) = slots(model, &cols, state, &base_geo, start, cx);
    let lift = if head.height > 0.0 { 0.0 } else { opening_lift(model, &cols, &tops, start, &base_geo, cx) };
    for slot in &mut tops {
        slot.top -= lift;
    }
    let end = column.map_or(end - lift, |w| into_columns(&mut tops, t, &cols, end - lift, w + st.column_gap));
    let viewport = body.height().max(0.0);
    let lanes = if column.is_some() {
        st.two_column_min + st.column_gap + st.two_column_min
    } else if summary || (state.expanded() && !t.is_empty() && look(t, &cols, 0) == ItemLook::Lead) {
        st.two_column_min.min(st.row_max_width)
    } else {
        st.row_max_width
    };
    let natural = widget_core::natural::Natural::size(st.pad_x + lanes + st.pad_x, end + st.pad_bottom);
    let extent = if column.is_some() {
        end + st.pad_bottom
    } else {
        let fixed = usize::from(!tops.is_empty() && look(t, &cols, 0) == ItemLook::Lead);
        let list = &mut tops[fixed..];
        let mut spans: Vec<(f32, f32)> = list.iter().map(|s| (s.top, s.height)).collect();
        let frame = &cx.styles.frame;
        let (extent, _) = widget_core::list::stack(&mut spans, end + st.pad_bottom, viewport, frame.row_tighten);
        for (slot, (top, height)) in list.iter_mut().zip(spans) {
            (slot.top, slot.height) = (top, height);
        }
        extent
    };
    let mut bands: Vec<f32> = tops.iter().map(|s| s.top).collect();
    bands.sort_by(f32::total_cmp);
    let (scroll, window) = {
        let track = widget_core::Track::new(extent, viewport, |y| widget_core::list::band_of(bands.len(), |i| bands[i], extent, y));
        let scroll = track.clamp(state.list.scroll.at());
        (scroll, track.window(scroll))
    };
    let shown: Vec<usize> = (0..t.len()).filter(|&i| tops[i].height > 0.0 && tops[i].top + tops[i].height > scroll && tops[i].top < scroll + window).collect();

    let meters = Meters { model: &model.meters, cols: &meter_cols };
    let mut facts: Vec<(usize, RowFacts<'_>)> = shown.iter().map(|&i| (i, compose(t, &cols, i, &meters))).collect();
    let figures = (widest(&facts, RowKind::Meter, st.meter_figure, cx), widest(&facts, RowKind::Item, st.item_meter_figure, cx));
    let meter_widths = crate::meter::row::Widths::of(facts.iter().filter_map(|(_, f)| if let RowFacts::Meter(r) = f { Some(&r.meter) } else { None }), cx);
    let geo = Geo { meter_figure: figures.0, item_meter_figure: figures.1, meter_widths, ..base_geo };
    let geo = Geo { tile_names: tile_names(model, &cols, &geo, &tops, &meters, cx), meter_names: meter_names(model, &cols, &geo, &tops, &meters, cx), ..geo };

    let next_cols = next.map(|n| crate::meter::Cols::of(&n.meters.rows));
    let next_meters = next.zip(next_cols.as_ref()).map(|(n, c)| Meters { model: &n.meters, cols: c });

    let (mut kept, before) = match prior {
        Some(p) if p.geo == geo && next.map(|n| n.meters.rows.columns()) == p.next.map(|n| n.meters.rows.columns()) => (p.rows, Some((p.model, p.next))),
        _ => (Vec::new(), None),
    };
    let mut visible = Vec::with_capacity(facts.len());
    for (i, f) in &mut facts {
        let i = *i;
        let key = &t.rows()[i].key;
        let slot = tops[i];
        let row_kind = kind(t, &cols, i);
        let folded = row_kind == RowKind::Section && state.is_folded(key);
        let ruled = row_kind == RowKind::Section && (i > 0 || head.height > 0.0);
        let focused = state.list.keyboard && matches!(&state.list.focus, Some(CardTarget::Row(k)) if k == key);
        let hovered = matches!(&state.list.hover, Some(CardTarget::Row(k)) if k == key) || state.list.opens(&key.0);
        let mk = meter_key(t, &cols, i);
        let reused = before.and_then(|(pm, pn)| {
            let j = kept.iter().position(|p| &p.key == key)?;
            let p = &kept[j];
            let was = at(&pm.rows, p.index, key)?;
            let pk = meter_key(&pm.rows, &cols, was.1);
            let meter_same = pk == mk && unchanged(meter_at(Some(model), mk), meter_at(Some(pm), pk), None) && unchanged(meter_at(next, mk), meter_at(pn, pk), None);
            let context = meter_same && p.slot.height == slot.height && p.slot.x0 == slot.x0 && p.slot.x1 == slot.x1 && p.kind == row_kind && p.focused == focused && p.hovered == hovered && p.folded == folded && p.ruled == ruled && p.head == dated_heads[i].clone().or_else(|| heads[i].clone()) && p.undated == (undated[i] || unfigured[i]);
            (row_stamp((t, i), Some((was, p.stamp)), None, context) == p.stamp).then_some(j)
        });
        if let Some(j) = reused {
            let mut p = kept.swap_remove(j);
            p.slot = slot;
            p.index = i;
            visible.push(p);
            continue;
        }
        let later = next_meters.as_ref().and_then(|nm| {
            let k = mk?;
            let j = nm.model.rows.position(k)?;
            Some(crate::meter::compose(&nm.model.rows, nm.cols, &nm.model.spec.0, j))
        });
        if let RowFacts::Item(item) = f {
            if undated[i] {
                item.date = None;
            }
            if unfigured[i] {
                item.figure = None;
            }
        }
        let row = draw::row(f, later.as_ref(), (&model.spec.0, &model.meters.spec.0), &geo, (slot, folded, ruled, heads[i].as_deref(), dated_heads[i].as_deref()), cx);
        let date = match f {
            RowFacts::Item(item) => item.date.and_then(|d| d.hour()),
            _ => None,
        };
        let mut ids = Ids::row(key);
        if matches!(f, RowFacts::Item(item) if item.look == ItemLook::Lead) {
            ids.marks = ids.marks.child(&row.spoken.name);
        }
        visible.push(Placed { index: i, key: key.clone(), kind: row_kind, slot, focused, hovered, folded, ruled, head: dated_heads[i].clone().or_else(|| heads[i].clone()), undated: undated[i] || unfigured[i], marks: row.marks, spoken: row.spoken, unshown: row.unshown, said: row.said, date, ids, stamp: Stamp::fresh() });
    }
    CardLayout { body, cols, meter_cols, geo, head, head_top, tops, bands, viewport, window, extent, scroll, visible, folding, natural }
}

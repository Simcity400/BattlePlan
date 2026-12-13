use scene_marks::{Key, Rect, Stamp};
use widget_core::model::{Cell, RowKey, Table};
use widget_core::stamp::{At, row_stamp, unchanged};
use widget_core::ctx::FlagSet;
use widget_core::{Art, Ctx, ListState, Previous, Rows, TextValue};

use crate::meter::facts::{Cols, Facts, cell, compose, heading, is_heading, line_of};
use crate::meter::family::Meters;
use crate::meter::model::MeterModel;
use crate::meter::row::{ChipLook, ChipSpot, Columns, Presence, Row, Widths, chip_width, flagged_name, name_fits, place, place_chip, place_heading};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MeterTarget {
    Row(RowKey),
}

impl MeterTarget {
    pub fn row(&self) -> &RowKey {
        match self {
            MeterTarget::Row(k) => k,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeterState {
    pub list: ListState<MeterTarget>,
    pub folded: Vec<RowKey>,
    pub every: bool,
}

impl MeterState {
    pub fn is_folded(&self, key: &RowKey) -> bool {
        self.folded.contains(key)
    }

    pub fn toggled(&self, key: &RowKey) -> MeterState {
        let mut state = self.clone();
        match state.folded.iter().position(|k| k == key) {
            Some(at) => {
                state.folded.remove(at);
            }
            None => state.folded.push(key.clone()),
        }
        state
    }

    pub fn saved(&self) -> Vec<String> {
        let mut keys: Vec<String> = self.folded.iter().map(|k| k.as_str().to_owned()).collect();
        keys.sort_unstable();
        keys
    }

    pub fn with_saved(&self, folded: &[String]) -> MeterState {
        MeterState { folded: folded.iter().map(|k| RowKey::from(k.as_str())).collect(), ..self.clone() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ids {
    pub slot: Key,
    pub group: Key,
    pub node: Key,
    pub marks: Key,
}

impl Ids {
    pub(crate) fn of(key: &RowKey) -> Self {
        let rk = key.as_str();
        Ids { slot: Key::of(("meter", "row", rk)), group: Key::of(("meter", "group", rk)), node: Key::of(("meter", "node", rk)), marks: Key::of(("meter", "marks", rk)) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub index: usize,
    pub key: RowKey,
    pub top: f32,
    pub height: f32,
    pub heading: bool,
    pub focused: bool,
    pub hovered: bool,
    pub folded: Option<bool>,
    pub row: Row,
    pub chip: Option<ChipSpot>,
    pub ids: Ids,
    pub stamp: Stamp,
}

impl Placed {
    pub fn target(&self, body: Rect) -> Rect {
        match self.chip {
            Some(c) => Rect::new(c.x0, 0.0, c.x1, self.height),
            None => Rect::new(body.x0, 0.0, body.x1, self.height),
        }
    }
}

#[derive(Clone, Debug)]
pub struct MeterLayout {
    pub body: Rect,
    pub lane: Rect,
    pub cols: Cols,
    pub columns: Columns,
    pub tops: Vec<(f32, f32)>,
    pub rows_top: f32,
    pub viewport: f32,
    pub window: f32,
    pub extent: f32,
    pub scroll: f32,
    pub chips: Vec<Option<ChipSpot>>,
    pub owner: (f32, f32),
    pub visible: Vec<Placed>,
    pub folding: bool,
    pub arrived: Vec<Key>,
    pub natural: widget_core::natural::Natural,
}

impl MeterLayout {
    pub fn row_rect(&self, i: usize) -> Rect {
        let (top, h) = self.tops.get(i).copied().unwrap_or_default();
        let y = self.rows_top + top - self.scroll;
        match self.chips.get(i).copied().flatten() {
            Some(c) => Rect::new(c.x0, y, c.x1, y + h),
            None => Rect::new(self.lane.x0, y, self.lane.x1, y + h),
        }
    }

    pub fn placed(&self, key: &RowKey) -> Option<&Placed> {
        self.visible.iter().find(|p| &p.key == key)
    }

    pub fn rows<'a>(&'a self, model: &'a MeterModel) -> RowsOf<'a> {
        RowsOf { model, layout: self }
    }
}

pub struct RowsOf<'a> {
    model: &'a MeterModel,
    layout: &'a MeterLayout,
}

pub(super) fn foldable(t: &Table, cols: &Cols, index: usize) -> bool {
    has_children(t, cols, index) && (0..t.len()).filter(|&i| is_heading(t, cols, i)).nth(1).is_some()
}

pub(super) fn has_children(t: &Table, cols: &Cols, index: usize) -> bool {
    index + 1 < t.len() && !is_heading(t, cols, index + 1)
}

impl Rows<MeterTarget> for RowsOf<'_> {
    fn len(&self) -> usize {
        self.model.rows.len()
    }

    fn target(&self, index: usize) -> MeterTarget {
        MeterTarget::Row(self.model.rows.rows()[index].key.clone())
    }

    fn position(&self, target: &MeterTarget) -> Option<usize> {
        let i = self.model.rows.position(target.row())?;
        self.layout.tops.get(i).is_some_and(|(_, h)| *h > 0.0).then_some(i)
    }

    fn is_heading(&self, index: usize) -> bool {
        let (table, cols) = (&self.model.rows, &self.layout.cols);
        self.layout.tops.get(index).is_none_or(|(_, h)| *h <= 0.0) || (is_heading(table, cols, index) && !has_children(table, cols, index))
    }

    fn span(&self, index: usize) -> (f32, f32) {
        self.layout.tops.get(index).copied().unwrap_or_default()
    }

    fn name(&self, index: usize) -> &str {
        crate::meter::facts::cell(&self.model.rows, index, self.layout.cols.name).text().and_then(TextValue::text).map_or("", |t| t.as_str())
    }

    fn viewport(&self) -> f32 {
        self.layout.viewport
    }

    fn extent(&self) -> f32 {
        self.layout.extent
    }
}

pub fn layout(model: &MeterModel, next: Option<&MeterModel>, state: &MeterState, body: Rect, cx: &Ctx<'_>) -> MeterLayout {
    layout_from(model, next, state, body, cx, None)
}

pub fn relayout(model: &MeterModel, next: Option<&MeterModel>, state: &MeterState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, Meters>) -> MeterLayout {
    layout_from(model, next, state, body, cx, Some(previous))
}

fn at<'a>(t: &'a Table, hint: usize, key: &RowKey) -> Option<At<'a, Cell>> {
    match t.rows().get(hint) {
        Some(r) if r.key == *key => Some((t, hint)),
        _ => t.position(key).map(|i| (t, i)),
    }
}

fn later<'a>(next: Option<&'a (&'a MeterModel, Cols)>, i: usize, key: &RowKey) -> Option<Facts<'a>> {
    let (n, nc) = next?;
    let (_, j) = at(&n.rows, i, key)?;
    (!is_heading(&n.rows, nc, j)).then(|| compose(&n.rows, nc, &n.spec.0, j))
}

struct Prior<'a> {
    model: &'a MeterModel,
    next: Option<&'a MeterModel>,
    cols: Cols,
    columns: Columns,
    rows: Vec<Placed>,
}

fn layout_from(model: &MeterModel, next: Option<&MeterModel>, state: &MeterState, body: Rect, cx: &Ctx<'_>, previous: Option<Previous<'_, Meters>>) -> MeterLayout {
    let st = &cx.styles.meter;
    let t = &model.rows;
    let folding = previous.as_ref().is_some_and(|p| p.state.folded != state.folded);
    let read_on = previous.as_ref().filter(|p| p.model.hour != model.hour).map(|p| p.model);
    let prior = previous
        .filter(|p| p.body == body && p.model.spec == model.spec && p.model.rows.columns() == t.columns())
        .map(|p| Prior { model: p.model, next: p.next, cols: p.layout.cols, columns: p.layout.columns, rows: p.layout.visible });
    let cols = prior.as_ref().map_or_else(|| Cols::of(t), |p| p.cols.clone());
    let presence = Presence::of(model);
    let spec = &model.spec.0;
    let lane = Rect::new(body.x0, body.y0, body.x1.min(body.x0 + st.pad_x + cx.styles.card.row_max_width + st.pad_x), body.y1);
    let width = lane.width();
    let base = Columns::fit(presence, Widths::default(), width, spec, cx);
    let x0 = (lane.x0 + st.pad_x).min(lane.x1);
    let x1 = (lane.x1 - st.pad_x).max(x0);
    let look = ChipLook::at(x1 - x0, cx);
    let owner = (x0, (x0 + if look.owner { st.chip_owner_width } else { base.media.0 }).min(x1));
    let chip_from = (owner.1 + st.name_gap).min(x1);

    let mut tops = Vec::with_capacity(t.len());
    let mut chips: Vec<Option<ChipSpot>> = if cols.chip.is_some() { vec![None; t.len()] } else { Vec::new() };
    let mut line: Option<(usize, f32, f32)> = None;
    let mut y = 0.0;
    let mut folded = false;
    for i in 0..t.len() {
        if is_heading(t, &cols, i) {
            folded = !state.every && foldable(t, &cols, i) && state.is_folded(&t.rows()[i].key);
        } else if folded {
            if let Some((last, ..)) = line.take() {
                chips[last].as_mut().expect("a placed chip").last = true;
            }
            tops.push((y, 0.0));
            continue;
        }
        let Some(key) = line_of(t, &cols, i) else {
            if let Some((last, ..)) = line.take() {
                chips[last].as_mut().expect("a placed chip").last = true;
            }
            let h = if is_heading(t, &cols, i) { st.section_height + st.section_after + if i > 0 { st.section_gap } else { 0.0 } } else { base.height };
            tops.push((y, h));
            y += h;
            continue;
        };
        let said = cols.chip.and_then(|c| t.cell(i, c).text().map(|n| (&*t.columns()[c].label, n)));
        let w = chip_width(cell(t, i, cols.pair).text(), said, look, &base, cx).min(x1 - chip_from);
        let same = line.filter(|&(last, ..)| line_of(t, &cols, last) == Some(key));
        let (first, top, at) = match same {
            Some((_, top, at)) if at > chip_from && at + w > x1 => (false, top + base.height, chip_from),
            Some((_, top, at)) => (false, top, at),
            None => {
                if let Some((last, ..)) = line {
                    chips[last].as_mut().expect("a placed chip").last = true;
                }
                (true, y, chip_from)
            }
        };
        chips[i] = Some(ChipSpot { x0: at, x1: at + w, first, last: false, look });
        tops.push((top, base.height));
        line = Some((i, top, at + w + st.chip_gap));
        y = top + base.height;
    }
    if let Some((last, ..)) = line {
        chips[last].as_mut().expect("a placed chip").last = true;
    }
    let extent = y;
    let natural = widget_core::natural::Natural::tall(extent + st.pad_y + st.pad_y);
    let rows_top = body.y0 + st.pad_y;
    let viewport = (body.height() - st.pad_y - st.pad_y).max(0.0);
    let frame = &cx.styles.frame;
    let (extent, _) = widget_core::list::stack(&mut tops, extent, viewport, frame.row_tighten);
    let (scroll, window) = {
        let track = widget_core::list::spans(&tops, extent, viewport);
        let scroll = track.clamp(state.list.scroll.at());
        (scroll, track.window(scroll))
    };
    let first = tops.partition_point(|(top, h)| top + h <= scroll);
    let last = first + tops[first..].partition_point(|(top, _)| *top < scroll + window);

    let next_rows = next.map(|n| (n, if n.rows.columns() == t.columns() { cols.clone() } else { Cols::of(&n.rows) }));
    let mut all: Vec<Option<Facts<'_>>> = (0..t.len()).map(|i| (!is_heading(t, &cols, i)).then(|| compose(t, &cols, spec, i))).collect();
    let facts = &all[first..last];
    let plain = || facts.iter().flatten().filter(|f| f.chip.is_none());
    let mut columns = Columns::fit(presence, Widths::of(plain(), cx), width, spec, cx);
    let note = columns.note;
    let too_wide = |f: &Facts<'_>| crate::meter::row::note_too_wide(f, note, cx);
    let held = prior.as_ref().is_some_and(|p| p.columns.short && p.columns.note == note);
    let ahead = || next_rows.as_ref().is_some_and(|(n, nc)| (0..n.rows.len()).any(|j| !is_heading(&n.rows, nc, j) && too_wide(&compose(&n.rows, nc, &n.spec.0, j))));
    columns.short = note > 0.0 && (held || all.iter().flatten().any(too_wide) || ahead());
    let chip_of = |i: usize| chips.get(i).copied().flatten();
    let listed = all.iter().enumerate().filter(|&(i, _)| chip_of(i).is_none()).filter_map(|(_, f)| f.as_ref().and_then(flagged_name));
    columns.names = FlagSet::all(listed.into_iter().all(|n| name_fits(n, columns.name, cx)));
    let media_room = if base.media.0 > 0.0 { base.media.0 + st.media_gap } else { 0.0 };
    let chip_names = FlagSet::all(all.iter().enumerate().all(|(i, f)| match (f, chip_of(i)) {
            (Some(f), Some(spot)) => {
                let owner_fits = !(spot.first && spot.look.owner) || f.name.filter(|_| f.picture.is_some_and(Art::is_flag)).is_none_or(|n| name_fits(n, owner.1 - owner.0 - media_room, cx));
                let pair_fits = !spot.look.names || f.pair.filter(|_| f.pair_picture.is_some_and(Art::is_flag)).is_none_or(|n| name_fits(n, spot.x1 - spot.x0 - base.media.0 - st.media_gap, cx));
                owner_fits && pair_fits
            }
            _ => true,
        }));
    columns.chip_names = chip_names;
    let base = Columns { chip_names, ..base };
    let facts = &mut all[first..last];

    let (mut kept, before) = match prior {
        Some(p) if p.columns == columns => {
            let same_next = next.map(|n| n.rows.columns()) == p.next.map(|n| n.rows.columns());
            (p.rows, Some((p.model, p.next, same_next)))
        }
        _ => (Vec::new(), None),
    };
    let span = (x0, x1);
    let mut visible = Vec::with_capacity(last - first);
    for (k, i) in (first..last).enumerate() {
        let key = &t.rows()[i].key;
        let (top, height) = tops[i];
        if height <= 0.0 {
            continue;
        }
        let head = facts[k].is_none();
        let shut = (head && foldable(t, &cols, i)).then(|| !state.every && state.is_folded(key));
        let focused = state.list.keyboard && state.list.focus.as_ref().is_some_and(|f| f.row() == key);
        let hovered = state.list.hover.as_ref().is_some_and(|h| h.row() == key);
        let chip = chips.get(i).copied().flatten();
        let reused = before.and_then(|(pm, pn, same_next)| {
            let j = kept.iter().position(|p| &p.key == key)?;
            let p = &kept[j];
            let was = at(&pm.rows, p.index, key)?;
            let next_same = same_next && unchanged(next.and_then(|n| at(&n.rows, i, key)), pn.and_then(|n| at(&n.rows, p.index, key)), None);
            let context = next_same && p.height == height && p.heading == head && p.focused == focused && p.hovered == hovered && p.chip == chip && p.folded == shut;
            (row_stamp((t, i), Some((was, p.stamp)), None, context) == p.stamp).then_some(j)
        });
        if let Some(j) = reused {
            let mut p = kept.swap_remove(j);
            p.top = top;
            p.index = i;
            visible.push(p);
            continue;
        }
        let row = match (facts[k].as_mut(), chip) {
            (Some(f), Some(spot)) => place_chip(f, spot, owner, &base, spec, cx),
            (Some(f), None) => {
                let n = later(next_rows.as_ref(), i, key);
                place(f, n.as_ref(), span, &columns, spec, cx)
            }
            (None, _) => place_heading(&heading(t, &cols, i), span, height, shut, cx),
        };
        visible.push(Placed { index: i, key: key.clone(), top, height, heading: head, focused, hovered, folded: shut, row, chip, ids: Ids::of(key), stamp: Stamp::fresh() });
    }
    let arrived = read_on.map(|was| visible.iter().filter(|p| was.rows.position(&p.key).is_none()).map(|p| p.ids.slot).collect()).unwrap_or_default();
    MeterLayout { body, lane, cols, columns, tops, rows_top, viewport, window, extent, scroll, chips, owner, visible, folding, arrived, natural }
}

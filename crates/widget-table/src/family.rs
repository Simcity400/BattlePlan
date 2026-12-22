use std::sync::Arc;

use scene_marks::Rect;
use widget_core::date::format_hour_span;
use widget_core::list::{ListEvent, ListRules};
use widget_core::model::RowKey;
use widget_core::tooltip::{TipRow, TipValue, Tone, Tooltip};
use widget_core::value::Direction;
use widget_core::{Button, Ctx, Drawn, Family, Hit, Input, Intent, Nav, Out, Previous, Rows, Shown};

use crate::facts::{self, name_of};
use crate::layout::{self, Mark, PlacedKind, Resize, TableLayout, TableState, TableTarget};
use crate::marks;
use crate::model::{Kind, TableCell, TableModel, Visibility};
use crate::order;

fn tables<'a>(cx: &Ctx<'a>) -> Ctx<'a> {
    cx.in_family(scene_style::TypeFamily::Tables)
}

pub struct TableFamily;

impl Family for TableFamily {
    type Model = TableModel;
    type State = TableState;
    type Layout = TableLayout;
    type Target = TableTarget;

    fn expanded(state: &mut TableState, on: bool) -> bool {
        if state.choices.opened == on {
            return false;
        }
        state.choices = Arc::new(crate::choices::Choices { opened: on, ..(*state.choices).clone() });
        true
    }

    fn retime(model: &TableModel, layout: &TableLayout, hour: i32) -> Option<crate::model::TableModelDelta> {
        let (lo, hi) = (hour.min(model.hour), hour.max(model.hour));
        let still = model.spec().gaps.iter().all(|g| g.last < lo || g.first > hi);
        (still && !layout.order.revealing && layout.next_shown.is_none()).then(|| crate::model::TableModelDelta { hour: Some(hour), ..crate::model::TableModelDelta::default() })
    }

    fn layout(model: &TableModel, next: Option<&TableModel>, state: &TableState, body: Rect, cx: &Ctx<'_>, previous: Option<Previous<'_, TableFamily>>) -> TableLayout {
        layout::layout(model, next, state, body, &tables(cx), previous)
    }

    fn marks(model: &TableModel, layout: &TableLayout, state: &TableState, cx: &Ctx<'_>, out: &mut Out<TableTarget>) {
        marks::marks(model, layout, state, &tables(cx), out);
    }

    fn reduce(model: &TableModel, layout: &TableLayout, state: &TableState, input: &Input<TableTarget>, cx: &Ctx<'_>) -> (TableState, Vec<Intent>) {
        reduce(model, layout, state, input, &tables(cx))
    }

    fn body_heading(model: &TableModel) -> Option<&str> {
        let [pane] = model.spec().panes.as_ref() else { return None };
        Some(pane.title.text()?.as_str())
    }

    fn foot(model: &TableModel, state: &TableState, _: &Ctx<'_>) -> widget_core::frame::Foot {
        layout::foot(model, state)
    }

    fn drawn_view(_: &TableModel, layout: &TableLayout) -> Option<widget_core::ViewDrawn> {
        (layout.top != layout.chosen).then(|| widget_core::ViewDrawn { view: None, refused: Vec::new(), shown: layout.top })
    }

    fn in_view(_: &TableModel, _: &TableState, layout: &TableLayout) -> Option<widget_core::frame::Foot> {
        layout.fitted_foot.clone()
    }

    fn stops(_: &TableModel, layout: &TableLayout) -> Vec<(TableTarget, Rect)> {
        layout.more.iter().map(|m| (TableTarget::Columns, m.rect)).collect()
    }

    fn empty(_: &TableModel, layout: &TableLayout) -> bool {
        layout.nav.is_empty() && layout.notice.is_none()
    }

    fn drillable(model: &TableModel) -> Option<&widget_core::Drillable> {
        model.spec().drill.as_ref()
    }

    fn list(state: &mut TableState) -> Option<&mut widget_core::ListState<TableTarget>> {
        Some(&mut state.list)
    }

    fn scroll_x(state: &mut TableState) -> Option<&mut f32> {
        Some(&mut state.scroll_x)
    }

    fn settle(model: &TableModel, layout: &TableLayout, state: &TableState) -> TableState {
        settled(model, layout, state)
    }

    fn pointed(model: &TableModel, state: &TableState, layout: &TableLayout) -> Option<TableTarget> {
        if state.resizing.is_some() || state.dragging.is_some() {
            return None;
        }
        let target = state.list.pointed(&layout.rows(model))?;
        let by_keys = state.list.hover.is_none();
        match (&target, &state.cell) {
            (TableTarget::Row(k), Some(c)) if by_keys && layout.fit.cols.iter().any(|col| model.columns()[col.column].key == *c) => Some(TableTarget::Cell(k.clone(), c.clone())),
            _ => Some(target),
        }
    }

    fn tooltip(model: &TableModel, layout: &TableLayout, target: &TableTarget, posed: Option<Rect>) -> Option<Tooltip> {
        let anchor = posed.map(|r| match target {
            TableTarget::Head(_) | TableTarget::HeadTool(..) | TableTarget::Collect(_) | TableTarget::Columns => r,
            _ => Rect::new(layout.body.x0, r.y0, layout.body.x1, r.y1),
        });
        tooltip(model, layout, target).map(|t| Tooltip { anchor: anchor.unwrap_or(t.anchor), ..t })
    }


    fn natural(_: &TableModel, layout: &TableLayout, _: &TableState) -> Option<widget_core::natural::Natural> {
        Some(layout.natural)
    }

    fn drawn(model: &TableModel, layout: &TableLayout) -> Vec<Drawn> {
        drawn(model, layout)
    }

    fn unshown(model: &TableModel, layout: &TableLayout, shown: &dyn Fn(&widget_core::Art) -> bool) -> Vec<Drawn> {
        let rows = layout.placed.iter().filter(|p| !p.ghost && p.kind == PlacedKind::Row);
        let marks = rows.flat_map(|p| p.outs.iter().flat_map(move |out| out.marks.iter().map(move |mark| (p, out.column, mark))));
        marks
            .filter_map(|(p, column, mark)| {
                let (art, item) = match mark {
                    Mark::TrimmedArt { art, .. } => (art, 0),
                    Mark::Art { art, item, .. } => (art, (*item)?),
                    _ => return None,
                };
                (!shown(art)).then(|| Drawn { subject: p.key.0.clone(), fact: facts::Field::Art(item).name(&model.columns()[column].key), shown: Shown::Missing })
            })
            .collect()
    }

    fn outlives_art(model: &TableModel, layout: &TableLayout, cx: &Ctx<'_>) -> bool {
        let icons = layout.heads.iter().filter(|head| model.look(head.column).subject.is_none()).filter_map(|head| head.icon.as_ref());
        !icons.map(|(_, art)| art).any(|art| widget_core::art::missing(art, cx))
    }
}

pub fn sort_after_click(model: &TableModel, current: Option<(u16, Direction)>, column: &Arc<str>) -> Option<(Arc<str>, Direction)> {
    let keyed = |c: u16| model.columns().get(usize::from(c)).map(|col| col.key.clone());
    let current_key = current.and_then(|(c, d)| keyed(c).map(|k| (k, d)));
    let Some(at) = model.column(column) else { return current_key };
    let look = &model.spec().looks[at];
    if !order::sortable(model.spec(), at) {
        return current_key;
    }
    Some(match current_key {
        Some((c, d)) if c == *column => (c, if d == Direction::Descending { Direction::Ascending } else { Direction::Descending }),
        _ => (column.clone(), if look.kind.text_like() { Direction::Ascending } else { Direction::Descending }),
    })
}

fn stored_order(model: &TableModel) -> Option<&widget_models::table::Stored> {
    model.spec().stored.as_ref().filter(|_| model.spec().order == widget_models::table::Order::Stored)
}

pub(crate) fn stored_picks(model: &TableModel, stored: &widget_models::table::Stored, column: &Arc<str>) -> Vec<Intent> {
    use widget_core::body::{Action, Pick};
    let Some(choice) = stored.choice(column) else { return Vec::new() };
    let label = model.column(column).map_or_else(|| column.to_string(), |at| model.columns()[at].label.to_string());
    let current = model.spec().sort.and_then(|(at, _)| model.columns().get(usize::from(at))).is_some_and(|held| held.key == *column);
    let reversed = current && !stored.reversed;
    let mut picks = Vec::new();
    if !current {
        picks.push(Intent::State(Action::Pick(Pick::new(&stored.option, choice, &label))));
    }
    if reversed != stored.reversed {
        picks.push(Intent::State(Action::Pick(Pick::toggle(&stored.reverse, reversed, &label))));
    }
    picks
}

pub use widget_models::table::exact_text;

fn row_of(model: &TableModel, target: &TableTarget) -> Option<usize> {
    target.row().and_then(|k| model.rows.position(k))
}

fn toggle(model: &TableModel, l: &TableLayout, state: &mut TableState, key: &RowKey) {
    let Some(row) = model.rows.position(key) else { return };
    let open = l.is_open(model, row, &state.open);
    Arc::make_mut(&mut state.open).insert(key.clone(), !open);
}

fn unfold(model: &TableModel, state: &mut TableState, row: usize) {
    let parent = model.rows.info(row).parent.clone();
    let more = match model.rows.info(row).fold {
        Some(widget_models::table::Fold::More(_)) => Some(row),
        _ => (0..model.rows.len()).find(|&r| matches!(model.rows.info(r).fold, Some(widget_models::table::Fold::More(_))) && model.rows.info(r).parent == parent),
    };
    let Some(more) = more else { return };
    let all = order::showing_all(&model.rows, more, &state.open);
    Arc::make_mut(&mut state.open).insert(model.rows.key(more).clone(), !all);
}

fn column_key(model: &TableModel, column: usize) -> Option<Arc<str>> {
    model.columns().get(column).map(|c| c.key.clone())
}

fn settled(model: &TableModel, l: &TableLayout, state: &TableState) -> TableState {
    let mut s = state.clone();
    if model.spec().log.is_some() {
        s.list.scroll.shift(l.scroll - s.list.scroll.at());
    }
    s.list = s.list.settled(&l.rows(model));
    if s.cell.as_ref().is_some_and(|k| !l.fit.cols.iter().any(|c| model.columns()[c.column].key == *k)) {
        s.cell = None;
    }
    s.scroll_x = s.scroll_x.clamp(0.0, l.max_scroll_x);
    let figures = || l.fit.cols.iter().filter(|c| model.look(c.column).kind == Kind::Figure);
    let held = figures().count() == s.forms.len() && figures().all(|c| s.forms.get(&model.columns()[c.column].key) == Some(&c.form));
    if !held {
        s.forms = Arc::new(figures().map(|c| (model.columns()[c.column].key.clone(), c.form)).collect());
    }
    if model.spec().log.is_some() {
        let at = s.list.scroll.at();
        let in_place = |p: &crate::layout::Placed| l.nav_of(p.line).is_some_and(|i| l.span(i).0 == p.top);
        let top = l.placed.iter().filter(|p| !p.ghost && p.kind == crate::layout::PlacedKind::Row && p.top + p.height > at && in_place(p)).min_by(|a, b| a.top.total_cmp(&b.top));
        s.anchor = match top.filter(|_| at > 0.0) {
            Some(p) => Some(crate::layout::Anchor { key: p.key.clone(), top: p.top, scroll: at, newest: state.anchor.as_ref().map_or_else(|| crate::layout::newest(model), |a| a.newest) }),
            None => None,
        };
    }
    s.seen = model.spec().paged.and(l.panes.first()).map(|pane| (s.list.scroll.at().max(0.0) / pane.geo.base.max(1.0)) as u64);
    s
}

fn reveal_row(model: &TableModel, l: &TableLayout, s: &mut TableState) {
    let rows = l.rows(model);
    if let Some(i) = s.list.focus.as_ref().and_then(|t| rows.position(t)) {
        s.list.reveal(i, &rows);
    }
}

fn reveal_column(model: &TableModel, l: &TableLayout, s: &mut TableState) {
    let Some(c) = s.cell.as_ref().and_then(|k| l.fit.cols.iter().find(|c| model.columns()[c.column].key == *k)) else { return };
    if c.pinned {
        return;
    }
    let view = l.fit.room;
    s.scroll_x = s.scroll_x.max(c.x + c.width - view).min(c.x - l.fit.pinned_w).clamp(0.0, l.max_scroll_x);
}

fn page(l: &TableLayout, at: usize, down: bool) -> usize {
    let pane = l.nav[at].0;
    let lo = l.nav.partition_point(|&(p, _)| p < pane);
    let hi = l.nav.partition_point(|&(p, _)| p <= pane);
    let (top, h) = l.span(at);
    let mut i = at;
    if down {
        let reach = top + h + l.viewport;
        while i + 1 < hi && l.span(i + 1).0 + l.span(i + 1).1 <= reach {
            i += 1;
        }
        i.max((at + 1).min(hi - 1))
    } else {
        let reach = top - l.viewport;
        while i > lo && l.span(i - 1).0 >= reach {
            i -= 1;
        }
        i.min(at.saturating_sub(1).max(lo))
    }
}

fn activate(model: &TableModel, l: &TableLayout, s: &mut TableState, target: &TableTarget, intents: &mut Vec<Intent>, cx: &Ctx<'_>) {
    match target {
        TableTarget::Head(c) => {
            if let Some(detail) = model.column(c).and_then(|column| model.look(column).subject.as_ref())
                .and_then(|subject| subject.detail.as_ref()).filter(|d| cx.offers(&d.detail))
            {
                intents.push(Intent::OpenDetail(widget_core::family::Open::new(detail.detail.clone(), detail.subject.clone())));
                return;
            }
            match (model.spec().drill.as_ref().and_then(|d| d.part(c)), stored_order(model)) {
                (Some(into), _) => intents.push(Intent::Drill(into.clone())),
                (None, Some(stored)) => intents.extend(stored_picks(model, stored, c)),
                (None, None) => s.sort = sort_after_click(model, order::effective_sort(model.spec(), order::wanted(model, &s.sort)), c),
            }
        }
        TableTarget::Toggle(k) => toggle(model, l, s, k),
        TableTarget::HeadTool(column, tool) => intents.extend(picked(model, column, *tool)),
        TableTarget::Collect(k) => {
            if let Some(collect) = model.rows.position(k).and_then(|row| model.rows.info(row).collect.clone()) {
                intents.push(Intent::Collect { into: collect.into, option: collect.option, key: k.0.clone() });
            }
        }
        TableTarget::Group { .. } | TableTarget::Gap { .. } | TableTarget::Edge(_) => {}
        TableTarget::Columns => intents.push(Intent::ChooseColumns),
        TableTarget::Fresh => {
            s.list.scroll.glide(0.0);
            s.anchor = None;
        }
        TableTarget::Row(k) | TableTarget::Cell(k, _) => {
            let Some(row) = model.rows.position(k) else { return };
            if let Some(into) = model.row_drill(row) {
                intents.push(Intent::Drill(into.clone()));
                return;
            }
            let info = model.rows.info(row);
            if info.fold.is_some() {
                unfold(model, s, row);
                return;
            }
            let action = matches!(target, TableTarget::Cell(_, c) if model.column(c).is_some_and(|c| model.look(c).kind == Kind::Action && matches!(model.rows.cell(row, c), TableCell::Action(_))));
            match info.detail.as_ref().filter(|d| cx.offers(&d.detail)) {
                Some(d) => intents.push(Intent::OpenDetail(widget_core::family::Open::new(d.detail.clone(), d.subject.clone()))),
                None if info.branch && !action => toggle(model, l, s, k),
                None => {}
            }
        }
    }
}

fn resize(model: &TableModel, l: &TableLayout, s: &mut TableState, input: &Input<TableTarget>, cx: &Ctx<'_>) -> bool {
    match (input, &s.resizing) {
        (Input::Press { at, over: Some(Hit { target: TableTarget::Edge(key), .. }), button: Button::Primary }, _) => {
            let Some(c) = l.fit.cols.iter().find(|c| model.columns()[c.column].key == *key) else { return false };
            s.resizing = Some(Resize { column: key.clone(), from: at.x, width: c.width - c.lead - c.trail, before: s.choices.clone() });
            true
        }
        (Input::Move { at, .. } | Input::Release { at, button: Button::Primary, .. }, Some(r)) => {
            if at.x == r.from {
                s.choices = r.before.clone();
            } else {
                let st = &cx.styles.table;
                let wanted = (r.width + at.x - r.from).clamp(st.column_min_width, st.column_max_width) / cx.tokens.scale.factor();
                let width = u16::try_from(wanted.round() as i64).unwrap_or(u16::MAX);
                if s.choices.column(&r.column).width != Some(width) {
                    s.choices = Arc::new(r.before.with_column(&r.column, |c| c.width = Some(width)));
                }
            }
            if let Input::Release { over, .. } = input {
                s.list.hover = over.as_ref().map(|hit| hit.target.clone());
                s.resizing = None;
            }
            true
        }
        (Input::Leave | Input::Focus { on: false }, Some(r)) => {
            s.choices = r.before.clone();
            s.resizing = None;
            false
        }
        _ => false,
    }
}

fn drag_subject(model: &TableModel, s: &mut TableState, input: &Input<TableTarget>, cx: &Ctx<'_>) -> Option<layout::SubjectDrag> {
    match input {
        Input::Press { at, button: Button::Primary, over: Some(Hit { target: TableTarget::Head(column), .. }) }
            if model.column(column).is_some_and(|i| model.look(i).subject.is_some()) => {
            s.dragging = Some(layout::SubjectDrag { column: column.clone(), start: *at, at: *at, moved: false });
        }
        Input::Move { at, .. } | Input::Release { at, button: Button::Primary, .. } => {
            let drag = s.dragging.as_mut()?;
            drag.at = *at;
            drag.moved |= (at.x - drag.start.x).hypot(at.y - drag.start.y) > ListRules::of(cx).click_slop;
            if matches!(input, Input::Release { .. }) {
                return s.dragging.take().filter(|drag| drag.moved);
            }
        }
        Input::Leave | Input::Focus { on: false } | Input::Key { nav: Nav::Escape, .. } | Input::Press { .. } => s.dragging = None,
        _ => {}
    }
    None
}

fn dropped(model: &TableModel, l: &TableLayout, s: &mut TableState, drag: layout::SubjectDrag) -> Option<Intent> {
    let option = model.spec().picks.clone()?;
    let target = &model.columns()[drag.destination(l, model)?.column].key;
    let mut keys = subjects(model);
    let from = keys.iter().position(|key| *key == drag.column)?;
    let to = keys.iter().position(|key| key == target)?;
    if from == to {
        return None;
    }
    keys.remove(from);
    keys.insert(to, drag.column);
    if to == 0 {
        s.scroll_x = 0.0;
    }
    Some(Intent::Rows { option, keys })
}

pub fn reduce(model: &TableModel, l: &TableLayout, state: &TableState, input: &Input<TableTarget>, cx: &Ctx<'_>) -> (TableState, Vec<Intent>) {
    let mut s = settled(model, l, state);
    if resize(model, l, &mut s, input, cx) {
        return (s, Vec::new());
    }
    let rows = l.rows(model);
    let mut intents = Vec::new();
    if model.spec().picks.is_some() && let Some(drag) = drag_subject(model, &mut s, input, cx) {
        intents.extend(dropped(model, l, &mut s, drag));
        s.list = s.list.reduce(&Input::Leave, &rows, &ListRules::of(cx)).0;
        return (s, intents);
    }
    let columns = &l.fit.cols;
    let focus_row = s.list.focus.as_ref().and_then(|t| row_of(model, t));
    let cell_at = |s: &TableState| s.cell.as_ref().and_then(|k| columns.iter().position(|c| model.columns()[c.column].key == *k));
    if let Input::Key { nav, mods, .. } = input {
        match nav {
            Nav::Char(c) if mods.ctrl && c.eq_ignore_ascii_case(&'c') => {
                if let Some(r) = focus_row {
                    let text = match cell_at(&s) {
                        Some(i) => exact_text(model, r, columns[i].column),
                        None => columns.iter().map(|c| exact_text(model, r, c.column)).collect::<Vec<_>>().join("\t"),
                    };
                    intents.push(Intent::Copy { text });
                }
                return (s, intents);
            }
            Nav::Right => {
                if let Some(r) = focus_row {
                    let key = model.rows.key(r).clone();
                    if s.cell.is_none() && !l.is_open(model, r, &s.open) && model.rows.info(r).branch {
                        toggle(model, l, &mut s, &key);
                    } else {
                        let next = cell_at(&s).map_or(0, |i| (i + 1).min(columns.len().saturating_sub(1)));
                        s.cell = columns.get(next).and_then(|c| column_key(model, c.column));
                        reveal_column(model, l, &mut s);
                    }
                    s.list.keyboard = true;
                }
                return (s, intents);
            }
            Nav::Left => {
                if let Some(r) = focus_row {
                    let key = model.rows.key(r).clone();
                    match cell_at(&s) {
                        Some(i) if i > 0 => {
                            s.cell = columns.get(i - 1).and_then(|c| column_key(model, c.column));
                            reveal_column(model, l, &mut s);
                        }
                        Some(_) => s.cell = None,
                        None if l.is_open(model, r, &s.open) => toggle(model, l, &mut s, &key),
                        None => {
                            if let Some(p) = &model.rows.info(r).parent {
                                s.list.focus = Some(TableTarget::Row(p.clone()));
                                reveal_row(model, l, &mut s);
                            }
                        }
                    }
                    s.list.keyboard = true;
                }
                return (s, intents);
            }
            Nav::PageDown | Nav::PageUp => {
                if let Some(at) = s.list.focus.as_ref().and_then(|t| rows.position(t)) {
                    s.list.focus = Some(l.target(page(l, at, *nav == Nav::PageDown)));
                    s.list.keyboard = true;
                    s.list.paged(if *nav == Nav::PageDown { 1 } else { -1 }, &rows);
                    reveal_row(model, l, &mut s);
                    return (s, intents);
                }
            }
            _ => {}
        }
    }
    if let Input::Wheel { delta, .. } = input
        && delta.x != 0.0
    {
        s.scroll_x = (s.scroll_x + delta.x).clamp(0.0, l.max_scroll_x);
    }
    let before = s.list.focus.clone();
    let (list, events) = s.list.reduce(input, &rows, &ListRules::of(cx));
    s.list = list;
    if let Some(TableTarget::Head(_) | TableTarget::Edge(_) | TableTarget::Fresh | TableTarget::Columns) = s.list.focus {
        s.list.focus = before.clone();
    }
    if s.list.focus != before
        && let Some(TableTarget::Cell(k, c)) = s.list.focus.clone()
    {
        s.cell = Some(c);
        s.list.focus = Some(TableTarget::Row(k));
    }
    for e in events {
        match e {
            ListEvent::Activate(target) => {
                let target = match (&target, cell_at(&s)) {
                    (TableTarget::Row(k), Some(i)) if matches!(input, Input::Key { .. }) => TableTarget::Cell(k.clone(), model.columns()[columns[i].column].key.clone()),
                    _ => target,
                };
                activate(model, l, &mut s, &target, &mut intents, cx);
            }
            ListEvent::Menu => intents.push(Intent::Control(widget_core::FrameControl::Menu)),
        }
    }

    (s, intents)
}

fn subjects(model: &TableModel) -> Vec<Arc<str>> {
    model.columns().iter().zip(model.spec().looks.iter()).filter(|(_, look)| look.subject.is_some()).map(|(c, _)| c.key.clone()).collect()
}

fn picked(model: &TableModel, column: &Arc<str>, tool: crate::layout::HeadTool) -> Option<Intent> {
    let option = model.spec().picks.clone()?;
    let keys = subjects(model);
    let keys = match tool {
        crate::layout::HeadTool::Baseline => std::iter::once(column.clone()).chain(keys.into_iter().filter(|key| key != column)).collect(),
        crate::layout::HeadTool::Remove => keys.into_iter().filter(|key| key != column).collect(),
    };
    Some(Intent::Rows { option, keys })
}

fn head_tip(model: &TableModel, l: &TableLayout, column: usize) -> Option<Tooltip> {
    let look = model.spec().looks.get(column)?;
    let label = model.columns()[column].label.to_string();
    let head = l.heads.iter().find(|h| h.column == column);
    if head.is_some_and(|h| h.whole) {
        return None;
    }
    let anchor = head.map_or(l.body, |h| h.rect);
    let title = match crate::layout::head_unit(&label, look.unit.as_deref()) {
        Some(u) => format!("{label} ({u})"),
        None => label,
    };
    Some(Tooltip::new(title, None, Vec::new(), anchor))
}

pub const DESCRIPTION: &str = "Description";

fn icon_details(title: &str, icons: &[crate::model::Icon], anchor: Rect) -> Tooltip {
    let mut groups: Vec<(String, Vec<&crate::model::Icon>)> = Vec::new();
    for icon in icons {
        let detail = icon.detail.as_ref().map_or_else(String::new, |text| facts::text_of(text).drawn);
        if let Some((_, group)) = groups.iter_mut().find(|(date, _)| *date == detail) {
            group.push(icon);
        } else {
            groups.push((detail, vec![icon]));
        }
    }
    groups.sort_by_key(|(_, group)| group.len());
    let mut rows = Vec::new();
    for (detail, group) in groups {
        if let [icon] = group.as_slice() {
            rows.push(TipRow::new(icon.name.as_str(), TipValue::Text(detail)).label_icon(Some(&icon.art)));
            continue;
        }
        if !detail.is_empty() {
            rows.push(TipRow { divider: true, ..TipRow::new(detail, TipValue::Text(String::new())).strong() });
        }
        for icon in group {
            rows.push(TipRow::new(icon.name.as_str(), TipValue::Text(String::new())).label_icon(Some(&icon.art)));
        }
    }
    Tooltip::new(title, None, rows, anchor)
}

pub fn tooltip(model: &TableModel, l: &TableLayout, target: &TableTarget) -> Option<Tooltip> {
    match target {
        TableTarget::Head(c) => return head_tip(model, l, model.column(c)?),
        TableTarget::HeadTool(c, tool) => {
            let column = model.column(c)?;
            let anchor = l.heads.iter().find(|h| h.column == column).map_or(l.body, |h| h.rect);
            return Some(Tooltip::new(tool.label(), None, Vec::new(), anchor));
        }
        TableTarget::Collect(k) => {
            let (anchor, on) = l.placed(k).and_then(|p| p.collect)?;
            return Some(Tooltip::new(if on { crate::layout::COMPARING } else { crate::layout::COMPARE }, None, Vec::new(), anchor));
        }
        TableTarget::Edge(_) => return None,
        TableTarget::Columns => {
            let more = l.more.as_ref()?;
            let rows = l.fit.hidden.iter().map(|&c| TipRow::new(model.columns()[c].label.to_string(), TipValue::Text(String::new()))).collect();
            return Some(Tooltip::new(more.text_label(), None, rows, more.rect));
        }
        _ => {}
    }
    let line_anchor = |id: &order::LineId| l.placed.iter().find(|p| &p.id == id).map_or(l.body, |p| Rect::new(l.body.x0, l.rows_top + p.top - l.scroll, l.body.x1, l.rows_top + p.top - l.scroll + p.height));
    if let TableTarget::Gap { pane, first } = target {
        let id = order::LineId::Gap { pane: *pane, first: *first };
        let anchor = line_anchor(&id);
        let gl = l.order.lines.iter().find(|x| x.id == id)?;
        let order::LineKind::Gap(from, through) = gl.kind else { return None };
        let run = crate::layout::run(model, from, through);
        let (kind, ..) = crate::layout::gap_said(model, from, through)?;
        let rows = run.iter().map(|g| TipRow::new(g.kind.label(), TipValue::Text(format_hour_span(g.first, g.last.min(model.hour))))).collect();
        return Some(Tooltip::new(kind.label(), None, rows, anchor));
    }
    let key = target.row()?;
    let anchor = line_anchor(&order::LineId::Row(key.clone()));
    if crate::feed::of(model).is_some() {
        return crate::feed::tooltip(model, target, anchor, &l.placed(key).map_or_else(widget_core::tooltip::Seen::new, |p| p.said.clone()));
    }
    let row = model.rows.position(key)?;
    let info = model.rows.info(row);
    if let TableTarget::Cell(_, key) = target
        && let Some(column) = model.column(key)
        && let TableCell::Flags(crate::model::FlagList::Listed(flags, _)) = model.rows().cell(row, column)
        && flags.iter().any(|who| who.note.is_some())
    {
        let lines = flags.iter().map(|who| {
            let value = who.note.as_ref().map_or_else(String::new, |note| note.as_str().to_owned());
            TipRow::new(name_of(&who.name).drawn, TipValue::Text(value)).label_icon(who.art.as_ref())
        }).collect();
        return Some(Tooltip::new(model.columns()[column].label.to_string(), None, lines, anchor));
    }
    if let TableTarget::Cell(_, key) = target
        && let Some(column) = model.column(key)
        && let TableCell::Icons(crate::model::Icons::Listed(icons, _)) = model.rows().cell(row, column)
        && icons.iter().any(|icon| icon.detail.is_some())
    {
        return Some(icon_details(&model.columns()[column].label, icons, anchor));
    }
    let name = name_of(&info.name);
    let title = info.tip_title.as_ref().map_or_else(|| name.drawn.clone(), ToString::to_string);
    let mut rows = Vec::new();
    let placed = l.placed(key);
    if (l.fit.rank_w > 0.0 || l.fit.rank_folded) && info.parent.is_none() && !info.total && let Some(why) = l.order.unranked.as_deref() {
        rows.extend(facts::rank_row(0, Some(why)));
    } else if l.fit.rank_folded {
        rows.extend(placed.and_then(|p| facts::rank_row(p.rank, None)));
    }
    let out = |column: usize| placed.and_then(|p| p.outs.iter().find(|o| o.column == column));
    let flag_of = |column: usize| match model.rows().cell(row, column) {
        crate::model::TableCell::Who(w) => w.art.clone().filter(widget_core::Art::is_flag).map(|art| (art, name_of(&w.name).drawn)),
        _ => None,
    };
    let partner = flag_of(crate::model::INFO + 1).and_then(|_| {
        (crate::model::INFO + 1 + 1..model.columns().len()).find_map(|column| {
            let look = model.look(column);
            (look.kind == Kind::Who && !look.hideable && look.visibility != Visibility::Hidden).then(|| flag_of(column).map(|found| (column, found))).flatten()
        })
    });
    let mut listed = Vec::new();
    let mut dates = Vec::new();
    let mut seen = widget_core::tooltip::Seen::new().at(model.hour);
    let sorted = l.sort.map(|(c, _)| usize::from(c)).filter(|&c| c > 0 && c < model.columns().len());
    for column in sorted.into_iter().chain((1..model.columns().len()).filter(|&c| Some(c) != sorted)) {
        let look = model.look(column);
        let folds = column != crate::model::INFO + 1 && look.hideable && model.unheld(column).is_some();
        if look.visibility == Visibility::Hidden || matches!(look.kind, Kind::Mark | Kind::Action) || folds {
            continue;
        }
        if look.visibility == Visibility::Manual && out(column).is_none() && !l.fit.hidden.contains(&column) {
            continue;
        }
        if model.columns()[column].label.is_empty() && look.kind != Kind::Date {
            continue;
        }
        if partner.as_ref().is_some_and(|(paired, _)| *paired == column) {
            continue;
        }
        let focus = matches!(target, TableTarget::Cell(_, c) if *c == model.columns()[column].key);
        let whole = out(column).is_some_and(|o| !o.partial);
        let shown_whole = whole && !focus;
        let cell = facts::compose(model, row, column);
        if whole {
            for item in cell.items() {
                seen.shows(crate::facts::item_fact(cell.key, item.field), item.text().drawn.clone());
            }
        }
        if let (Some(hour), facts::Shape::Date(_, date)) = (info.hour, &cell.shape)
            && date.exact().is_some_and(|value| value.trunc() == i128::from(hour))
        {
            continue;
        }
        if column == crate::model::INFO + 1
            && out(column).is_some_and(|o| o.sub_whole)
            && let crate::model::TableCell::Who(w) = model.rows().cell(row, column)
            && let Some(sub) = &w.sub
        {
            seen.shows(widget_core::tooltip::Of::sub(), name_of(sub).drawn);
        }
        if !shown_whole && let Some(pair) = pair_row(&cell, look.led) {
            listed.push(pair);
            continue;
        }
        if !shown_whole && let Some(list) = list_row(&cell) {
            listed.push(list);
            continue;
        }
        let unit = crate::layout::head_unit(&model.columns()[column].label, look.unit.as_deref()).filter(|_| l.heads.iter().any(|h| h.column == column && !h.whole));
        let unsaid = look.inapplicable.as_deref() == Some("");
        let after_list = listed.last().is_some_and(|row| matches!(row.value, TipValue::List(_)));
        let outcomes = look.kind == Kind::Figure && matches!(look.tone, crate::model::Tone::Positive | crate::model::Tone::Negative);
        let tips = cell
            .tip_rows(focus, &title, whole && unit.is_none())
            .into_iter()
            .map(|tip| tip.unit(unit))
            .filter(|tip| !(unsaid && matches!(tip.value, TipValue::NotApplicable)))
            .filter(|tip| !shown_whole || !tip.value.is_missing())
            .enumerate()
            .map(|(i, tip)| if i == 0 && after_list && outcomes { TipRow { divider: true, ..tip } } else { tip });
        if look.kind == Kind::Date {
            dates.extend(tips);
        } else if partner.is_some() && look.kind == Kind::Who {
            rows.extend(tips);
        } else {
            listed.extend(tips);
        }
    }
    rows.extend(listed.into_iter().map(|row| {
        let dated = seen.dated(&row);
        row.seen(dated)
    }));
    rows.extend(info.tips.iter().map(facts::tip_line).map(|row| {
        let shown = seen.shows_row(&row) || seen.dated(&row);
        row.seen(shown)
    }));
    if let Some(first) = dates.iter_mut().find(|date| !matches!(date.value, TipValue::NotRecorded | TipValue::NotApplicable)) {
        first.divider = true;
    }
    rows.extend(dates.into_iter().map(|date| if date.strong { date } else { date.tone(Tone::Muted) }));
    let art = match model.rows().cell(row, crate::model::INFO + 1) {
        crate::model::TableCell::Who(w) => w.art.clone(),
        _ => None,
    };
    let named = partner.is_none() && matches!(out(crate::model::INFO + 1), Some(o) if !o.partial) && !info.tip_title.as_ref().is_some_and(|t| **t != *name.drawn);
    let (pair, pair_art) = match partner {
        Some((_, (flag, other))) => (Some(widget_core::tooltip::Pair::new(title.clone(), other)), Some(flag)),
        None => (None, None),
    };
    let cut = matches!(out(crate::model::INFO + 1), Some(o) if o.partial && !o.sub_whole);
    let sub = match model.rows().cell(row, crate::model::INFO + 1) {
        crate::model::TableCell::Who(w) if cut => w.sub.as_ref().map(|s| name_of(s).drawn).filter(|s| !s.is_empty() && *s != name.drawn),
        _ => None,
    };
    rows.extend(info.tip_note.as_deref().map(|note| TipRow::new(DESCRIPTION, TipValue::Text(note.to_owned()))));
    let tip = Tooltip::new(title, Some(info.hour.unwrap_or(model.hour)), rows, anchor).art(art).sub(sub);
    let tip = match pair {
        Some(pair) => Tooltip { pair_art, ..tip.paired(pair) },
        None => tip,
    };
    let title_seen = named && tip.sub.is_none();
    Some(Tooltip { title_seen, hour_seen: info.hour.is_none(), ..tip }.told())
}

fn list_row(cell: &facts::CellFacts<'_>) -> Option<TipRow> {
    let facts::Shape::List(list) = &cell.shape else { return None };
    if list.items.iter().any(|item| item.partial() || item.text().look.is_missing()) {
        return None;
    }
    let names: Vec<String> = list.items.iter().map(|item| item.text().unabbreviated.clone()).filter(|name| !name.is_empty()).collect();
    (names.len() > 1).then(|| TipRow::new(cell.label, TipValue::List(widget_core::tooltip::Listed::of(names))))
}

pub(crate) fn pair_row(cell: &facts::CellFacts<'_>, led: bool) -> Option<TipRow> {
    let facts::Shape::List(list) = &cell.shape else { return None };
    let ([a, b], [Some(from), Some(to)]) = (list.items.as_slice(), list.arts.as_slice()) else { return None };
    if !led {
        return None;
    }
    let mut row = TipRow::new("", TipValue::Pair(widget_core::tooltip::Pair::new(a.text().drawn.clone(), b.text().drawn.clone()))).art(Some((*from).clone()));
    row.pair_art = Some((*to).clone());
    Some(row)
}

pub fn drawn(model: &TableModel, l: &TableLayout) -> Vec<Drawn> {
    let mut out = Vec::new();
    let chrome: Arc<str> = Arc::from("");
    if l.notice.is_some() {
        out.push(Drawn { subject: chrome, fact: "notice".into(), shown: Shown::Missing });
    }
    for p in l.placed.iter().filter(|p| !p.ghost) {
        let subject: Arc<str> = match &p.id {
            order::LineId::Row(k) => k.0.clone(),
            order::LineId::Group { .. } | order::LineId::Gap { .. } => continue,
        };
        for (_, m) in p.marks.iter().chain(&p.scrolled) {
            if let Mark::Shown { field, shown } = m {
                out.push(Drawn { subject: subject.clone(), fact: field.name(""), shown: *shown });
            }
        }
        for o in &p.outs {
            let key = &model.columns()[o.column].key;
            for m in &o.marks {
                if let Mark::Shown { field, shown } = m {
                    out.push(Drawn { subject: subject.clone(), fact: field.name(key), shown: *shown });
                }
            }
        }
        let Some(row) = p.row else { continue };
        let said_elsewhere = l.fit.folded.iter().chain(&l.fit.idle);
        for &column in said_elsewhere {
            let key = &model.columns()[column].key;
            for item in facts::compose(model, row, column).items() {
                out.push(Drawn { subject: subject.clone(), fact: item.field.name(key), shown: item.shown() });
            }
        }
    }
    out
}

pub fn sorted_keys(model: &TableModel, state: &TableState) -> Vec<RowKey> {
    order::fresh(model, order::wanted(model, &state.sort), &state.open).lines.iter().filter(|l| l.is_row()).map(|l| l.key.clone()).collect()
}

use std::sync::Arc;

use scene_marks::Rect;
use widget_core::date::format_hour_span;
use widget_core::list::{ListEvent, ListRules, clamp_scroll};
use widget_core::model::RowKey;
use widget_core::tooltip::{EXACT_VALUE, TipRow, TipValue, Tone, Tooltip};
use widget_core::value::Direction;
use widget_core::{Ctx, Family, Formatted, Input, Intent, Look, Nav, Out, Previous, Rows, Skeleton};

use crate::cells::{date_of, formatted, name_of, text_of};
use crate::layout::{self, TableLayout, TableState, TableTarget};
use crate::marks;
use crate::model::{FlagList, Kind, TableCell, TableModel, TipFigure, TipLine, TipTone};
use crate::order;

pub struct TableFamily;

impl Family for TableFamily {
    type Model = TableModel;
    type State = TableState;
    type Layout = TableLayout;
    type Target = TableTarget;

    const SKELETON: Skeleton = Skeleton::Rows;

    fn layout(model: &TableModel, next: Option<&TableModel>, state: &TableState, body: Rect, cx: &Ctx<'_>) -> TableLayout {
        layout::layout(model, next, state, body, cx)
    }

    fn relayout(model: &TableModel, next: Option<&TableModel>, state: &TableState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, TableFamily>) -> TableLayout {
        layout::relayout(model, next, state, body, cx, previous)
    }

    fn marks(model: &TableModel, layout: &TableLayout, state: &TableState, cx: &Ctx<'_>, out: &mut Out<TableTarget>) {
        marks::marks(model, layout, state, cx, out);
    }

    fn reduce(model: &TableModel, layout: &TableLayout, state: &TableState, input: &Input<TableTarget>, cx: &Ctx<'_>) -> (TableState, Vec<Intent>) {
        reduce(model, layout, state, input, cx)
    }

    fn pointed(model: &TableModel, state: &TableState, layout: &TableLayout) -> Option<TableTarget> {
        let target = state.list.pointed(layout)?;
        let by_keys = state.list.pinned.is_none() && state.list.hover.is_none();
        match (&target, &state.cell) {
            (TableTarget::Row(k), Some(c)) if by_keys && layout.fit.cols.iter().any(|col| model.columns()[col.column].key == *c) => Some(TableTarget::Cell(k.clone(), c.clone())),
            _ => Some(target),
        }
    }

    fn tooltip(model: &TableModel, layout: &TableLayout, target: &TableTarget) -> Option<Tooltip> {
        tooltip(model, layout, target)
    }

    fn drawn(model: &TableModel, layout: &TableLayout) -> Vec<widget_core::Drawn> {
        let look = |r: usize, c: usize| match model.rows.cell(r, c) {
            TableCell::Figure(f) => formatted(&f.value, &model.columns()[c].format).look,
            TableCell::Hour(v) => formatted(v, &model.columns()[c].format).look,
            TableCell::Text(t, _) => text_of(t).look,
            _ => Look::Figure,
        };
        layout
            .placed
            .iter()
            .filter(|p| !p.ghost)
            .filter_map(|p| p.row.map(|r| (p, r)))
            .flat_map(|(p, r)| p.cells().map(move |s| widget_core::Drawn { subject: p.key.0.clone(), fact: model.columns()[s.column].key.to_string(), shown: widget_core::Shown::of(look(r, s.column)) }))
            .collect()
    }
}

fn shown_columns(l: &TableLayout) -> Vec<usize> {
    l.fit.cols.iter().map(|c| c.column).collect()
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

fn copied(f: &Formatted) -> String {
    match f.look {
        Look::Partial | Look::AtLeast => f.spoken.clone(),
        _ => f.exact.clone(),
    }
}

pub fn exact_text(model: &TableModel, row: usize, column: usize) -> String {
    let Some(col) = model.columns().get(column) else { return String::new() };
    let format = &col.format;
    let value = |v: &widget_core::Value| copied(&formatted(v, format));
    match model.rows.cell(row, column) {
        TableCell::Figure(f) => {
            let mut text = value(&f.value);
            if let Some(of) = &f.of {
                text = format!("{text} / {}", value(of));
            }
            if let Some(note) = &f.note {
                text = format!("{text} {}", note.as_str());
            }
            text
        }
        TableCell::Text(t, _) => copied(&text_of(t)),
        TableCell::Who(w) => copied(&name_of(&w.name)),
        TableCell::Hour(v) => copied(&date_of(v)),
        TableCell::WinRate(w) => format!("{}\u{2013}{}", value(&w.won), value(&w.lost)),
        TableCell::Stock(s) => format!("{} \u{2212} {} = {}", value(&s.produced), value(&s.need), value(&s.balance)),
        TableCell::Status(s) => copied(&text_of(&s.word)),
        TableCell::Pair(p) => format!("{} / {}", value(&p.a), value(&p.b)),
        TableCell::Flags(FlagList::Listed(f)) => f.iter().map(|w| copied(&name_of(&w.name))).collect::<Vec<_>>().join(", "),
        TableCell::Flags(FlagList::Absent(v)) => value(v),
        TableCell::Icons(crate::model::Icons::Listed(i)) => i
            .iter()
            .map(|x| match x.count.filter(|c| *c > 1) {
                Some(c) => format!("{} \u{d7}{c}", x.name.as_str()),
                None => x.name.as_str().to_owned(),
            })
            .collect::<Vec<_>>()
            .join(", "),
        TableCell::Icons(crate::model::Icons::Missing(r)) => format!("Not recorded: {r}"),
        TableCell::Action(t) => t.as_str().to_owned(),
        TableCell::Info(_) | TableCell::Blank | TableCell::Mark(_) => String::new(),
    }
}

fn row_of(model: &TableModel, target: &TableTarget) -> Option<usize> {
    target.row().and_then(|k| model.rows.position(k))
}

fn toggle(model: &TableModel, state: &mut TableState, key: &RowKey) {
    let Some(row) = model.rows.position(key) else { return };
    let open = order::is_open(&model.rows, row, &state.open);
    state.open.insert(key.clone(), !open);
}

fn column_key(model: &TableModel, column: usize) -> Option<Arc<str>> {
    model.columns().get(column).map(|c| c.key.clone())
}

fn navigable(l: &TableLayout, target: &Option<TableTarget>) -> bool {
    target.as_ref().is_none_or(|t| l.position(t).is_some())
}

fn reconciled(model: &TableModel, l: &TableLayout, state: &TableState) -> TableState {
    let mut s = state.clone();
    for t in [&mut s.list.focus, &mut s.list.hover, &mut s.list.pinned] {
        if !navigable(l, t) {
            *t = None;
        }
    }
    if s.cell.as_ref().is_some_and(|k| !l.fit.cols.iter().any(|c| model.columns()[c.column].key == *k)) {
        s.cell = None;
    }
    s.list.scroll = l.scroll;
    s.scroll_x = l.scroll_x;
    s
}

fn reveal_row(l: &TableLayout, s: &mut TableState) {
    let Some(i) = s.list.focus.as_ref().and_then(|t| l.position(t)) else { return };
    let (top, h) = l.span(i);
    if top < s.list.scroll {
        s.list.scroll = top;
    } else if top + h > s.list.scroll + l.viewport {
        s.list.scroll = top + h - l.viewport;
    }
    s.list.scroll = clamp_scroll(s.list.scroll, l);
}

fn reveal_column(model: &TableModel, l: &TableLayout, s: &mut TableState) {
    let Some(c) = s.cell.as_ref().and_then(|k| l.fit.cols.iter().find(|c| model.columns()[c.column].key == *k)) else { return };
    if c.pinned {
        return;
    }
    let view = l.panes.first().map_or(0.0, |p| p.width);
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

fn activate(model: &TableModel, l: &TableLayout, s: &mut TableState, target: &TableTarget, intents: &mut Vec<Intent>) {
    match target {
        TableTarget::Head(c) => {
            let _ = l;
            s.sort = sort_after_click(model, order::effective_sort(model.spec(), order::wanted(model, &s.sort)), c);
        }
        TableTarget::Toggle(k) => toggle(model, s, k),
        TableTarget::Group { .. } | TableTarget::Gap { .. } => {}
        TableTarget::Row(k) | TableTarget::Cell(k, _) => {
            let Some(row) = model.rows.position(k) else { return };
            let info = model.rows.info(row);
            let action = matches!(target, TableTarget::Cell(_, c) if model.column(c).is_some_and(|c| model.look(c).kind == Kind::Action && matches!(model.rows.cell(row, c), TableCell::Action(_))));
            if info.branch && !action {
                toggle(model, s, k);
                return;
            }
            if let Some(d) = &info.detail {
                intents.push(Intent::OpenDetail { detail: d.detail.clone(), subject: d.subject.clone() });
            } else if let Some(h) = info.seek {
                intents.push(Intent::Seek { hour: h });
            } else if let Some(tag) = &info.country {
                intents.push(Intent::ShowCountry { tag: tag.clone() });
            }
        }
    }
}

pub fn reduce(model: &TableModel, l: &TableLayout, state: &TableState, input: &Input<TableTarget>, cx: &Ctx<'_>) -> (TableState, Vec<Intent>) {
    let mut s = reconciled(model, l, state);
    let mut intents = Vec::new();
    let columns = shown_columns(l);
    let focus_row = s.list.focus.as_ref().and_then(|t| row_of(model, t));
    let cell_at = |s: &TableState| s.cell.as_ref().and_then(|k| columns.iter().position(|&c| model.columns()[c].key == *k));
    if let Input::Key { nav, mods, .. } = input {
        match nav {
            Nav::Char(c) if mods.ctrl && c.eq_ignore_ascii_case(&'c') => {
                if let Some(r) = focus_row {
                    let text = match cell_at(&s) {
                        Some(i) => exact_text(model, r, columns[i]),
                        None => columns.iter().map(|&c| exact_text(model, r, c)).collect::<Vec<_>>().join("\t"),
                    };
                    intents.push(Intent::Copy { text });
                }
                return (s, intents);
            }
            Nav::Right => {
                if let Some(r) = focus_row {
                    let key = model.rows.key(r).clone();
                    if s.cell.is_none() && !order::is_open(&model.rows, r, &s.open) && model.rows.info(r).branch {
                        toggle(model, &mut s, &key);
                    } else {
                        let next = cell_at(&s).map_or(0, |i| (i + 1).min(columns.len().saturating_sub(1)));
                        s.cell = columns.get(next).and_then(|&c| column_key(model, c));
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
                            s.cell = columns.get(i - 1).and_then(|&c| column_key(model, c));
                            reveal_column(model, l, &mut s);
                        }
                        Some(_) => s.cell = None,
                        None if order::is_open(&model.rows, r, &s.open) => toggle(model, &mut s, &key),
                        None => {
                            if let Some(p) = &model.rows.info(r).parent {
                                s.list.focus = Some(TableTarget::Row(p.clone()));
                                reveal_row(l, &mut s);
                            }
                        }
                    }
                    s.list.keyboard = true;
                }
                return (s, intents);
            }
            Nav::PageDown | Nav::PageUp => {
                if let Some(at) = s.list.focus.as_ref().and_then(|t| l.position(t)) {
                    s.list.focus = Some(l.target(page(l, at, *nav == Nav::PageDown)));
                    s.list.keyboard = true;
                    reveal_row(l, &mut s);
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
    let (list, events) = s.list.reduce(input, l, &ListRules::of(cx));
    s.list = list;
    if let Some(TableTarget::Head(_)) = s.list.focus {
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
                    (TableTarget::Row(k), Some(i)) if matches!(input, Input::Key { .. }) => TableTarget::Cell(k.clone(), model.columns()[columns[i]].key.clone()),
                    _ => target,
                };
                activate(model, l, &mut s, &target, &mut intents);
            }
            ListEvent::Menu { target, at } => {
                let subject = target.as_ref().and_then(TableTarget::row).map(|k| k.0.clone());
                intents.push(Intent::Menu { at: at.map(|p| (p.x.round() as i32, p.y.round() as i32)), subject });
            }
        }
    }

    (s, intents)
}

fn tip_tone(t: TipTone) -> Tone {
    match t {
        TipTone::Default => Tone::Default,
        TipTone::Positive => Tone::Positive,
        TipTone::Negative => Tone::Negative,
        TipTone::Muted => Tone::Muted,
    }
}

fn tip_row(line: &TipLine) -> TipRow {
    let value = match &line.figure {
        TipFigure::Value(v, f) => TipValue::of(&formatted(v, f)),
        TipFigure::Text(t) => TipValue::of(&text_of(t)),
    };
    let mut row = TipRow::new(line.label.to_string(), value).tone(tip_tone(line.tone));
    row.indent = line.indent;
    row.divider = line.divider;
    row.strong = line.strong;
    row
}

pub fn tooltip(model: &TableModel, l: &TableLayout, target: &TableTarget) -> Option<Tooltip> {
    if let TableTarget::Head(c) = target {
        let column = model.column(c)?;
        let look = model.spec().looks.get(column)?;
        let label = model.columns()[column].label.to_string();
        let mut rows = Vec::new();
        if let Some(r) = &look.missing {
            rows.push(TipRow::new(label.clone(), TipValue::NotRecorded(r.to_string())));
        }
        let anchor = l.heads.iter().find(|h| h.column == column).map_or(l.body, |h| h.rect);
        return Some(Tooltip { title: label, hour: None, rows, note: look.hint.as_ref().map(ToString::to_string), anchor });
    }
    let line_anchor = |id: &order::LineId| l.placed.iter().find(|p| &p.id == id).map_or(l.body, |p| Rect::new(l.body.x0, l.rows_top + p.top - l.scroll, l.body.x1, l.rows_top + p.top - l.scroll + p.height));
    if let TableTarget::Gap { pane, first } = target {
        let id = order::LineId::Gap { pane: *pane, first: *first };
        let anchor = line_anchor(&id);
        let gl = l.order.lines.iter().find(|x| x.id == id)?;
        let order::LineKind::Gap(g) = gl.kind else { return None };
        let gap = model.spec().gaps.get(usize::from(g))?;
        let span = format_hour_span(gap.first, gap.last.min(model.hour));
        return Some(Tooltip { title: "Not recorded".to_owned(), hour: None, rows: vec![TipRow::new("Span", TipValue::Text(span))], note: Some(gap.reason.to_string()), anchor });
    }
    let key = target.row()?;
    let anchor = line_anchor(&order::LineId::Row(key.clone()));
    let row = model.rows.position(key)?;
    let info = model.rows.info(row);
    let name = name_of(&info.name);
    let title = info.tip_title.as_ref().map_or_else(|| name.drawn.clone(), ToString::to_string);
    let mut rows = Vec::new();
    if name.look.is_missing() || matches!(name.look, widget_core::Look::Partial) {
        rows.push(TipRow::new("Name", TipValue::of(&name)));
    }
    for column in 1..model.columns().len() {
        let look = model.look(column);
        if matches!(look.kind, Kind::Mark | Kind::Action) {
            continue;
        }
        let label = model.columns()[column].label.to_string();
        if label.is_empty() && look.kind != Kind::Date {
            continue;
        }
        let format = &model.columns()[column].format;
        let cell = model.rows.cell(row, column);
        let focus = matches!(target, TableTarget::Cell(_, c) if *c == model.columns()[column].key);
        let tone = |r: TipRow| if focus { r.tone(Tone::Positive) } else { r };
        match cell {
            TableCell::Blank | TableCell::Info(_) | TableCell::Mark(_) | TableCell::Action(_) => {}
            TableCell::Figure(f) if !f.tips.is_empty() => rows.extend(f.tips.iter().map(tip_row)),
            TableCell::Figure(f) => {
                let fv = formatted(&f.value, format);
                if !fv.look.is_missing() && fv.exact != fv.drawn && focus {
                    rows.push(TipRow::new(EXACT_VALUE, TipValue::Exact(fv.exact.clone())));
                }
                rows.push(tone(TipRow::new(label.clone(), TipValue::of(&fv))));
                if let Some(of) = &f.of {
                    rows.push(TipRow::new(format!("{label} (of)"), TipValue::of(&formatted(of, format))));
                }
            }
            TableCell::Who(w) => {
                let f = name_of(&w.name);
                if f.drawn != title || f.look.is_missing() {
                    rows.push(tone(TipRow::new(label, TipValue::of(&f))));
                }
            }
            TableCell::Text(t, _) => {
                let f = text_of(t);
                if f.drawn != title || f.look.is_missing() {
                    rows.push(tone(TipRow::new(label, TipValue::of(&f))));
                }
            }
            TableCell::Hour(v) => rows.push(tone(TipRow::new(if label.is_empty() { "Date".to_owned() } else { label }, TipValue::of(&date_of(v))))),
            TableCell::WinRate(w) => {
                rows.push(TipRow::new("Won", TipValue::of(&formatted(&w.won, format))));
                rows.push(TipRow::new("Lost", TipValue::of(&formatted(&w.lost, format))));
            }
            TableCell::Stock(s) => {
                rows.push(TipRow::new("Produced", TipValue::of(&formatted(&s.produced, format))));
                rows.push(TipRow::new("Needed", TipValue::of(&formatted(&s.need, format))));
                rows.push(tone(TipRow::new("Balance", TipValue::of(&formatted(&s.balance, format)))));
            }
            TableCell::Status(st) => rows.push(tone(TipRow::new(label, TipValue::of(&text_of(&st.word))))),
            TableCell::Pair(p) => {
                let (la, lb) = match &look.head {
                    Some(crate::model::HeadGroup::Pair(a, b)) => (a.to_string(), b.to_string()),
                    _ => (String::new(), String::new()),
                };
                rows.push(TipRow::new(format!("{label} ({la})"), TipValue::of(&formatted(&p.a, format))));
                rows.push(TipRow::new(format!("{label} ({lb})"), TipValue::of(&formatted(&p.b, format))));
            }
            TableCell::Flags(FlagList::Absent(v)) => rows.push(TipRow::new(label, TipValue::of(&formatted(v, format)))),
            TableCell::Flags(FlagList::Listed(f)) => {
                let names: Vec<String> = f.iter().map(|w| name_of(&w.name).drawn).collect();
                rows.push(TipRow::new(label, TipValue::Text(names.join(", "))));
            }
            TableCell::Icons(crate::model::Icons::Listed(i)) => {
                let names: Vec<String> = i.iter().map(|x| x.name.as_str().to_owned()).collect();
                rows.push(TipRow::new(label, TipValue::Text(if names.is_empty() { "None".to_owned() } else { names.join(", ") })));
            }
            TableCell::Icons(crate::model::Icons::Missing(r)) => rows.push(TipRow::new(label, TipValue::NotRecorded(r.to_string()))),
        }
    }
    rows.extend(info.tips.iter().map(tip_row));
    let note: Vec<&str> = [info.tip_note.as_deref(), info.tip_action.as_deref()].into_iter().flatten().collect();
    Some(Tooltip { title, hour: Some(info.hour.unwrap_or(model.hour)), rows, note: (!note.is_empty()).then(|| note.join(" \u{b7} ")), anchor })
}

pub fn sorted_keys(model: &TableModel, state: &TableState) -> Vec<RowKey> {
    order::fresh(model, order::wanted(model, &state.sort), &state.open).lines.iter().filter(|l| l.is_row()).map(|l| l.key.clone()).collect()
}

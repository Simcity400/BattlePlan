
use scene_marks::Rect;
use widget_core::date::format_hour_span;
use widget_core::list::{ListEvent, ListRules, clamp_scroll};
use widget_core::model::RowKey;
use widget_core::tooltip::{EXACT_VALUE, TipRow, TipValue, Tone, Tooltip};
use widget_core::value::Direction;
use widget_core::{Ctx, Family, Input, Intent, Nav, Out, Skeleton};

use crate::cells::{date_of, formatted, name_of, text_of};
use crate::layout::{self, TableLayout, TableState, TableTarget};
use crate::marks;
use crate::model::{Kind, TableCell, TableModel, TipFigure, TipLine, TipTone};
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

    fn marks(model: &TableModel, layout: &TableLayout, state: &TableState, cx: &Ctx<'_>, out: &mut Out<TableTarget>) {
        marks::marks(model, layout, state, cx, out);
    }

    fn reduce(model: &TableModel, layout: &TableLayout, state: &TableState, input: &Input<TableTarget>, cx: &Ctx<'_>) -> (TableState, Vec<Intent>) {
        reduce(model, layout, state, input, cx)
    }

    fn pointed(_: &TableModel, state: &TableState, layout: &TableLayout) -> Option<TableTarget> {
        state.list.pointed(layout)
    }

    fn tooltip(model: &TableModel, layout: &TableLayout, target: &TableTarget) -> Option<Tooltip> {
        tooltip(model, layout, target)
    }
}

fn shown_columns(l: &TableLayout) -> Vec<usize> {
    l.fit.cols.iter().map(|c| c.column).collect()
}

pub fn sort_after_click(model: &TableModel, current: Option<(u16, Direction)>, column: u16) -> Option<(u16, Direction)> {
    let look = model.spec().looks.get(usize::from(column))?;
    if !look.sortable || !look.kind.sortable() || look.missing.is_some() {
        return current;
    }
    Some(match current {
        Some((c, d)) if c == column => (c, if d == Direction::Descending { Direction::Ascending } else { Direction::Descending }),
        _ => (column, if look.kind.text_like() { Direction::Ascending } else { Direction::Descending }),
    })
}

pub fn exact_text(model: &TableModel, row: usize, column: usize) -> String {
    let format = &model.columns()[column].format;
    match model.rows.cell(row, column) {
        TableCell::Figure(f) => formatted(&f.value, format).exact,
        TableCell::Text(t, _) => text_of(t).exact,
        TableCell::Who(w) => name_of(&w.name).exact,
        TableCell::Hour(v) => date_of(v).exact,
        TableCell::WinRate(a, b) => format!("{}\u{2013}{}", formatted(a, format).exact, formatted(b, format).exact),
        TableCell::Stock(s) => format!("{} \u{2212} {} = {}", formatted(&s.produced, format).exact, formatted(&s.need, format).exact, formatted(&s.balance, format).exact),
        TableCell::Status(s) => text_of(&s.word).exact,
        TableCell::Pair(p) => format!("{} / {}", formatted(&p.a, format).exact, formatted(&p.b, format).exact),
        TableCell::Flags(f) => f.iter().map(|w| name_of(&w.name).exact).collect::<Vec<_>>().join(", "),
        TableCell::Icons(crate::model::Icons::Listed(i)) => i.iter().map(|x| x.name.as_str().to_owned()).collect::<Vec<_>>().join(", "),
        TableCell::Icons(crate::model::Icons::Missing(r)) => format!("Not recorded: {r}"),
        TableCell::Action(t) => t.as_str().to_owned(),
        TableCell::Info(_) | TableCell::Blank | TableCell::Mark(_) => String::new(),
    }
}

fn row_of(model: &TableModel, target: &TableTarget) -> Option<usize> {
    target.row().and_then(|k| model.rows.position(k))
}

fn toggle(state: &mut TableState, key: &RowKey) {
    if !state.toggled.remove(key) {
        state.toggled.insert(key.clone());
    }
}

fn activate(model: &TableModel, l: &TableLayout, s: &mut TableState, target: &TableTarget, intents: &mut Vec<Intent>) {
    match target {
        TableTarget::Head(c) => {
            let _ = l;
            s.sort = sort_after_click(model, order::effective_sort(model.spec(), s.sort), *c);
        }
        TableTarget::Toggle(k) => toggle(s, k),
        TableTarget::Loading(_) => {}
        TableTarget::Row(k) | TableTarget::Cell(k, _) => {
            let Some(row) = model.rows.position(k) else { return };
            let info = model.rows.info(row);
            let action = matches!(target, TableTarget::Cell(_, c) if model.look(usize::from(*c)).kind == Kind::Action && matches!(model.rows.cell(row, usize::from(*c)), TableCell::Action(_)));
            if info.branch && !action {
                toggle(s, k);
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
    let mut s = state.clone();
    let mut intents = Vec::new();
    let columns = shown_columns(l);
    let focus_row = state.list.focus.as_ref().and_then(|t| row_of(model, t));
    if let Input::Key { nav, mods, .. } = input {
        match nav {
            Nav::Char(c) if mods.ctrl && c.eq_ignore_ascii_case(&'c') => {
                if let Some(r) = focus_row {
                    let text = match s.cell {
                        Some(c) => exact_text(model, r, usize::from(c)),
                        None => columns.iter().map(|&c| exact_text(model, r, c)).collect::<Vec<_>>().join("\t"),
                    };
                    intents.push(Intent::Copy { text });
                }
                return (s, intents);
            }
            Nav::Right => {
                if let Some(r) = focus_row {
                    let key = model.rows.key(r).clone();
                    if s.cell.is_none() && order::is_open(&model.rows, r, &s.toggled) == false && model.rows.info(r).branch {
                        toggle(&mut s, &key);
                    } else {
                        let at = s.cell.and_then(|c| columns.iter().position(|&x| x == usize::from(c)));
                        let next = at.map_or(0, |i| (i + 1).min(columns.len().saturating_sub(1)));
                        s.cell = columns.get(next).and_then(|&c| u16::try_from(c).ok());
                    }
                    s.list.keyboard = true;
                }
                return (s, intents);
            }
            Nav::Left => {
                if let Some(r) = focus_row {
                    let key = model.rows.key(r).clone();
                    let at = s.cell.and_then(|c| columns.iter().position(|&x| x == usize::from(c)));
                    match at {
                        Some(i) if i > 0 => s.cell = columns.get(i - 1).and_then(|&c| u16::try_from(c).ok()),
                        Some(_) => s.cell = None,
                        None if order::is_open(&model.rows, r, &s.toggled) => toggle(&mut s, &key),
                        None => {
                            if let Some(p) = &model.rows.info(r).parent {
                                s.list.focus = Some(TableTarget::Row(p.clone()));
                            }
                        }
                    }
                    s.list.keyboard = true;
                }
                return (s, intents);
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
    let (list, events) = state.list.reduce(input, l, &ListRules::of(cx));
    s.list = list;
    if let Some(TableTarget::Head(_)) = s.list.focus {
        s.list.focus = before.clone();
    }
    if s.list.focus != before
        && let Some(TableTarget::Cell(k, c)) = &s.list.focus
    {
        s.cell = Some(*c);
        s.list.focus = Some(TableTarget::Row(k.clone()));
    }
    for e in events {
        match e {
            ListEvent::Activate(target) => {
                let target = match (&target, s.cell) {
                    (TableTarget::Row(k), Some(c)) if matches!(input, Input::Key { .. }) => TableTarget::Cell(k.clone(), c),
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
    if let Some(w) = l.window
        && s.list.scroll != state.list.scroll
    {
        let base = l.panes.first().map_or(1.0, |p| p.geo.base).max(1.0);
        let scroll = clamp_scroll(s.list.scroll, l);
        let first = (scroll / base).floor() as u32;
        let count = (l.viewport / base).ceil() as u32 + 1;
        let held = l.order.lines.len() as u32;
        let overscan = cx.styles.table.overscan_rows_count;
        if first < w.offset || first + count > w.offset + held {
            let from = first.saturating_sub(overscan);
            intents.push(Intent::Rows { first: from, count: (count + overscan + overscan).min(w.total.saturating_sub(from)) });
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
    TipRow::new(line.label.to_string(), value).tone(tip_tone(line.tone))
}

pub fn tooltip(model: &TableModel, l: &TableLayout, target: &TableTarget) -> Option<Tooltip> {
    if let TableTarget::Head(c) = target {
        let column = usize::from(*c);
        let look = model.spec().looks.get(column)?;
        let label = model.columns()[column].label.to_string();
        let mut rows = Vec::new();
        if let Some(r) = &look.missing {
            rows.push(TipRow::new(label.clone(), TipValue::NotRecorded(r.to_string())));
        }
        let anchor = l.heads.iter().find(|h| h.column == column).map_or(l.body, |h| h.rect);
        return Some(Tooltip { title: label, hour: None, rows, note: look.hint.as_ref().map(ToString::to_string), anchor });
    }
    let key = target.row()?;
    let anchor = l.placed(key).map_or(l.body, |p| Rect::new(l.body.x0, l.rows_top + p.top - l.scroll, l.body.x1, l.rows_top + p.top - l.scroll + p.height));
    if let Some(gl) = l.order.lines.iter().find(|x| &x.key == key && matches!(x.kind, order::LineKind::Gap(_))) {
        let order::LineKind::Gap(g) = gl.kind else { return None };
        let gap = model.spec().gaps.get(usize::from(g))?;
        let span = format_hour_span(gap.first, gap.last.min(model.hour));
        return Some(Tooltip { title: "Not recorded".to_owned(), hour: None, rows: vec![TipRow::new("Span", TipValue::Text(span))], note: Some(gap.reason.to_string()), anchor });
    }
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
        if let Some(r) = &look.missing {
            rows.push(TipRow::new(label, TipValue::NotRecorded(r.to_string())));
            continue;
        }
        let format = &model.columns()[column].format;
        let cell = model.rows.cell(row, column);
        let focus = matches!(target, TableTarget::Cell(_, c) if usize::from(*c) == column);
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
            TableCell::WinRate(a, b) => {
                rows.push(TipRow::new("Won", TipValue::of(&formatted(a, format))));
                rows.push(TipRow::new("Lost", TipValue::of(&formatted(b, format))));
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
            TableCell::Flags(f) => {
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
    order::ordered(model, state.sort, &state.toggled).lines.iter().filter(|l| l.is_row()).map(|l| l.key.clone()).collect()
}

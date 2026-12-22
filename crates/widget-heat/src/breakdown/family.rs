use scene_marks::Rect;
use widget_core::list::{ListEvent, ListRules};
use widget_core::tooltip::{Of, TipRow, TipValue, Tooltip};
use widget_core::{Ctx, Drawn, Family, Format, HeldOption, Input, Intent, Nav, Out, Previous, Value};

use crate::breakdown::facts;
use crate::breakdown::layout::{self, BreakdownLayout, BreakdownState, Mark, Seen2};
use crate::breakdown::level::{self, Piece, Shown, Step, Tree};
use crate::breakdown::model::{BreakdownDelta, BreakdownModel, Form, col};
use widget_core::model::RowKey;

pub struct Breakdown;

const ROW: &str = "r:";
const OTHER: &str = "o:";
const LABEL: &str = "n:";

fn token(step: &Step) -> String {
    match step {
        Step::Row(k) => format!("{ROW}{}", k.as_str()),
        Step::Other { parent, from } => format!("{OTHER}{from}:{}", parent.as_ref().map_or("", |k| k.as_str())),
    }
}

fn step(token: &str) -> Option<Step> {
    if let Some(k) = token.strip_prefix(ROW) {
        return Some(Step::Row(RowKey::from(k)));
    }
    let rest = token.strip_prefix(OTHER)?;
    let (from, parent) = rest.split_once(':')?;
    Some(Step::Other { parent: (!parent.is_empty()).then(|| RowKey::from(parent)), from: from.parse().ok()? })
}

pub fn drill_to(model: &BreakdownModel, l: &BreakdownLayout, state: &BreakdownState, piece: &Piece) -> Option<Vec<Step>> {
    let tree = Tree::of(&model.rows);
    let t = &model.rows;
    let current = l.level.parent;
    let mut path = state.path.clone();
    match piece {
        Piece::Row(k) => {
            let i = t.position(k)?;
            if !level::drills(model, &tree, i) {
                return None;
            }
            path.extend(level::chain(model, &tree, i, current)?);
        }
        Piece::Other { parent, from } => {
            let at = parent.as_ref().and_then(|k| t.position(k));
            if at != current {
                path.extend(level::chain(model, &tree, at?, current)?);
            }
            path.push(Step::Other { parent: parent.clone(), from: *from });
        }
        Piece::Unaccounted(_) | Piece::Whole | Piece::Legend(_) => return None,
    }
    Some(path)
}

pub fn back(state: &BreakdownState) -> BreakdownState {
    let mut s = state.clone();
    if s.path.len() > s.root {
        s.path.pop();
    }
    s.list.hover = None;
    s.list.focus = None;
    s.list.scroll = widget_core::Scroll::default();
    s
}

impl Family for Breakdown {
    type Model = BreakdownModel;
    type State = BreakdownState;
    type Layout = BreakdownLayout;
    type Target = Piece;

    fn retime(_: &BreakdownModel, _: &BreakdownLayout, hour: i32) -> Option<BreakdownDelta> {
        Some(BreakdownDelta { hour: Some(hour), ..BreakdownDelta::default() })
    }

    fn expanded(state: &mut BreakdownState, on: bool) -> bool {
        std::mem::replace(&mut state.every, on) != on
    }

    fn changed_level(before: &BreakdownState, after: &BreakdownState) -> bool {
        before.path != after.path
    }

    fn layout(model: &BreakdownModel, next: Option<&BreakdownModel>, state: &BreakdownState, body: Rect, cx: &Ctx<'_>, previous: Option<Previous<'_, Breakdown>>) -> BreakdownLayout {
        layout::layout(model, next, state, body, cx, previous)
    }

    fn marks(model: &BreakdownModel, layout: &BreakdownLayout, state: &BreakdownState, cx: &Ctx<'_>, out: &mut Out<Piece>) {
        crate::breakdown::marks::marks(model, layout, state, cx, out);
    }

    fn reduce(model: &BreakdownModel, layout: &BreakdownLayout, state: &BreakdownState, input: &Input<Piece>, cx: &Ctx<'_>) -> (BreakdownState, Vec<Intent>) {
        if let Input::Key { nav: Nav::Escape, .. } = input
            && state.path.len() > state.root
        {
            return (back(state), Vec::new());
        }
        let (mut list, events) = state.list.reduce(input, &layout.rows(), &ListRules::of(cx));
        if layout.form == Form::Ring && matches!(input, Input::Move { .. }) {
            list.keyboard = false;
        }
        let mut next = BreakdownState { list, ..state.clone() };
        let mut intents = Vec::new();
        for e in events {
            match e {
                ListEvent::Activate(Piece::Legend(k)) if widget_core::legend_toggle::is_more(k.as_str()) => next.legend_open = !next.legend_open,
                ListEvent::Activate(Piece::Legend(k)) => intents.push(widget_core::legend_toggle::intent(&model.spec.0.hidden, k.as_str())),
                ListEvent::Activate(piece) => {
                    if let Some(path) = drill_to(model, layout, state, &piece) {
                        next.path = path;
                        next.list = widget_core::ListState::default();
                    }
                }
                ListEvent::Menu => intents.push(Intent::Control(widget_core::FrameControl::Menu)),
            }
        }
        (next, intents)
    }

    fn list(state: &mut BreakdownState) -> Option<&mut widget_core::ListState<Piece>> {
        Some(&mut state.list)
    }

    fn pointed(_model: &BreakdownModel, state: &BreakdownState, layout: &BreakdownLayout) -> Option<Piece> {
        layout::hovered(state, layout.form).cloned().filter(|t| matches!(t, Piece::Whole | Piece::Legend(_)) || layout.index.contains_key(t) || layout.anchors.contains_key(t))
    }

    fn settle(model: &BreakdownModel, layout: &BreakdownLayout, state: &BreakdownState) -> BreakdownState {
        let spec = &model.spec.0;
        let mut s = state.clone();
        let floor = s.root.max(s.held);
        if s.seen.as_ref().is_some_and(|seen| seen.hierarchy != spec.hierarchy) {
            s.path.truncate(floor);
        }
        let tree = Tree::of(&model.rows);
        let resolved = level::resolve(model, &tree, &s.path);
        s.path.truncate(resolved.depth.max(floor));
        if s.path != state.path {
            s.list = widget_core::ListState::default();
            return s;
        }
        let fresh = layout.fresh;
        s.colours = if fresh { layout.level.assigned.clone() } else { level::merge(&state.colours, &layout.level.assigned) };
        s.opened = layout.level.opened.clone();
        s.seen = Some(Seen2 { hour: model.hour, basis: spec.basis.clone(), hierarchy: spec.hierarchy.clone(), form: spec.form, path: s.path.clone() });
        s.list = s.list.settled(&layout.rows());
        if let Some(h) = s.list.hover.clone()
            && !layout.index.contains_key(&h)
            && !layout.anchors.contains_key(&h)
            && !matches!(h, Piece::Whole | Piece::Legend(_))
        {
            s.list.hover = None;
        }
        s
    }

    fn stops(_: &BreakdownModel, layout: &BreakdownLayout) -> Vec<(Piece, Rect)> {
        layout.picture.iter().filter_map(|m| match m {
            crate::breakdown::layout::Mark::Area { piece: piece @ Piece::Legend(_), rect } => Some((piece.clone(), *rect)),
            _ => None,
        }).collect()
    }

    fn tooltip(model: &BreakdownModel, layout: &BreakdownLayout, target: &Piece, posed: Option<Rect>) -> Option<Tooltip> {
        let tip = tooltip(model, layout, target)?;
        let anchor = posed.unwrap_or(tip.anchor);
        let anchor = layout.dial.filter(|d| d.contains(anchor.centre())).unwrap_or(anchor);
        Some(Tooltip { anchor, ..tip }.shown_at(model.hour))
    }


    fn natural(model: &BreakdownModel, layout: &BreakdownLayout, _: &BreakdownState) -> Option<widget_core::natural::Natural> {
        (!layout::says_nothing_in(model, layout)).then_some(layout.natural)
    }

    fn foot(model: &BreakdownModel, state: &BreakdownState, cx: &Ctx<'_>) -> widget_core::frame::Foot {
        layout::foot_of(model, state, cx)
    }

    fn body_total(layout: &BreakdownLayout) -> Option<Rect> {
        layout.centre_total
    }

    fn back_disc(layout: &BreakdownLayout) -> Option<Rect> {
        layout.centre_back
    }

    fn in_view(model: &BreakdownModel, state: &BreakdownState, layout: &BreakdownLayout) -> Option<widget_core::frame::Foot> {
        (layout.missing_root.is_none()).then(|| layout::foot_from(model, state, &layout.level))
    }

    fn back(model: Option<&BreakdownModel>, state: &BreakdownState) -> Option<widget_core::frame::Drill> {
        let model = model?;
        let d = layout::drilled_of(model, state)?;
        Some(widget_core::frame::Drill { title: Some(d.title), suffix: String::new(), parent: d.parent, path: d.path.into_iter().skip(1).collect() })
    }

    fn leave(state: &BreakdownState) -> BreakdownState {
        back(state)
    }

    fn drawn_view(_: &BreakdownModel, layout: &BreakdownLayout) -> Option<widget_core::ViewDrawn> {
        Some(widget_core::ViewDrawn { view: Some(layout.form.view()), refused: layout.refused.iter().map(|&form| refusal(form)).collect(), shown: None })
    }

    fn other_views_refused(model: &BreakdownModel, state: &BreakdownState, body: Rect, cx: &Ctx<'_>) -> Vec<(&'static str, &'static str)> {
        layout::refused_others(model, state, body, cx).into_iter().map(refusal).collect()
    }

    fn held_options(model: &BreakdownModel, state: &BreakdownState) -> Vec<HeldOption> {
        let level = state.path.iter().rev().find_map(|step| match step {
            Step::Row(key) => Some(key.clone()),
            Step::Other { parent, .. } => parent.clone(),
        });
        widget_models::breakdown::held_options_at(model, level.as_ref().map(|k| k.as_str()))
    }

    fn root_of(model: Option<&BreakdownModel>, state: &BreakdownState) -> Vec<String> {
        let mut out: Vec<String> = state.path.iter().map(token).collect();
        let names = model.map(|m| level::crumbs(m, &Tree::of(&m.rows), &state.path)).unwrap_or_default();
        out.extend(names.into_iter().map(|(name, _, _)| format!("{LABEL}{name}")));
        out
    }

    fn rooted(state: &BreakdownState, root: &[String]) -> BreakdownState {
        let steps: Vec<Step> = root.iter().filter_map(|t| step(t)).collect();
        let label = root.iter().filter_map(|t| t.strip_prefix(LABEL)).next_back().map(str::to_owned);
        let mut s = state.clone();
        if s.root == steps.len() && s.path.starts_with(&steps) && s.root_label == label {
            return s;
        }
        let kept: Vec<Step> = if s.path.starts_with(&steps) { s.path[steps.len()..].to_vec() } else { Vec::new() };
        s.path = steps.iter().cloned().chain(kept).collect();
        s.root = steps.len();
        s.root_label = label;
        s
    }

    fn holding(state: &BreakdownState, drill: &[String]) -> Option<BreakdownState> {
        let steps: Vec<Step> = drill.iter().filter_map(|t| step(t)).collect();
        if !steps.starts_with(&state.path[..state.root.min(state.path.len())]) {
            return Some(state.clone());
        }
        Some(BreakdownState { held: steps.len(), path: steps, list: widget_core::ListState::default(), ..state.clone() })
    }

    fn drawn(_model: &BreakdownModel, layout: &BreakdownLayout) -> Vec<Drawn> {
        layout
            .picture
            .iter()
            .filter_map(|m| match m {
                Mark::Shown { subject, fact, shown } => Some(Drawn { subject: subject.clone(), fact: (*fact).to_owned(), shown: *shown }),
                _ => None,
            })
            .collect()
    }
}

fn refusal(form: Form) -> (&'static str, &'static str) {
    (form.view(), if form == Form::Ring { facts::TOO_MANY_FOR_RING } else { facts::TOO_MANY_FOR_MOSAIC })
}

fn figure_row(model: &BreakdownModel, v: &Value) -> TipRow {
    let f = facts::figure(v, &model.spec.0.format, false);
    let label = facts::measure_words(model.spec.0.unit.as_deref(), &model.spec.0.label);
    TipRow::of(label, &f).strong().about(widget_core::tooltip::Of::field(FACT_AMOUNT))
}

pub(super) struct Share {
    pub of: Of,
    pub name: Option<String>,
    pub figure: String,
}

pub(super) fn shares(model: &BreakdownModel, layout: &BreakdownLayout, s: &Shown) -> Vec<Share> {
    let mut shares = Vec::new();
    let level = &layout.level;
    let parent = parent_of(layout, &s.piece);
    let over = over_level(model, layout);
    let adjusted = layout.form == Form::Ring && level.base.is_some()
        && (level.base != level::amount(&level.whole) || parent.is_some_and(|p| p.own.iter().any(|child| child.value.is_below_zero())));
    if adjusted && let Some(share) = s.share {
        shares.push(Share { of: share_of(over), name: Some("Ring".to_owned()), figure: facts::share_text(share) });
    } else {
        if let Some(whole) = whole_share(model, layout, s) {
            shares.push(Share { of: share_of(OVER_WHOLE), name: None, figure: facts::share_text(whole) });
        }
        if let Some(share) = s.share
            && level.base.is_some()
            && over.as_ref() != OVER_WHOLE
            && (parent.is_none() || layout.dial.is_some())
        {
            let name = if level.other.is_some() { Some(level::OTHER.to_owned()) } else { level.parent.map(|i| level::plain_name(&model.rows, i)) };
            if let Some(name) = name {
                shares.push(Share { of: share_of(over), name: Some(name), figure: facts::share_text(share) });
            }
        }
    }
    if let Some(parent) = parent && let Some(within) = s.within {
        shares.push(Share { of: share_of(piece_id(&parent.piece)), name: Some(parent.name.clone()), figure: facts::share_text(within) });
    }
    shares
}

pub(super) fn quantities(model: &BreakdownModel, s: &Shown) -> Vec<TipRow> {
    let spec = &model.spec.0;
    let mut rows = Vec::new();
    if let (Some(label), Some(i)) = (spec.count_label.as_deref(), s.row)
        && let Some(units) = model.rows.column(col::COUNT).and_then(|k| model.rows.cell(i, k).value())
    {
        rows.push(TipRow::of(label, &facts::figure(units, &Format::Integer, false)).about(Of::field("count")));
        if let Some(per) = spec.per_unit.as_deref() {
            let avg = facts::ratio(&s.value, units, spec.unit.as_deref()).map_or(TipValue::NotRecorded, TipValue::Figure);
            rows.push(TipRow::new(per, avg).about(Of::field("per unit")));
        }
    }
    rows
}

fn whole_share(model: &BreakdownModel, layout: &BreakdownLayout, s: &Shown) -> Option<f64> {
    let w = level::amount(layout.level.total(model)).filter(|w| *w > 0.0)?;
    let a = level::amount(&s.value)?;
    (a >= 0.0).then(|| (a / w).min(1.0))
}

fn parent_of<'a>(layout: &'a BreakdownLayout, piece: &Piece) -> Option<&'a Shown> {
    layout.level.parts.iter().find(|p| p.own.iter().any(|o| o.piece == *piece))
}

const BREAKDOWN: &str = "Breakdown";
pub(super) const FACT_AMOUNT: &str = "amount";
const FACT_SHARE: &str = "share";
const FACT_PART_SHARE: &str = "part share";
const OVER_WHOLE: &str = "whole";
const OVER_LEVEL: &str = "level";

fn share_of(over: impl Into<std::sync::Arc<str>>) -> widget_core::tooltip::Of {
    widget_core::tooltip::Of::field(FACT_SHARE).part(over)
}

fn over_level(model: &BreakdownModel, layout: &BreakdownLayout) -> std::sync::Arc<str> {
    let top = layout.level.parent.is_none() && layout.level.other.is_none();
    let whole = layout.level.base.is_some() && layout.level.base == level::amount(layout.level.total(model));
    std::sync::Arc::from(if top || whole { OVER_WHOLE } else { OVER_LEVEL })
}

fn drawn_over(model: &BreakdownModel, layout: &BreakdownLayout, s: &Shown) -> std::sync::Arc<str> {
    match (layout.level.base, parent_of(layout, &s.piece)) {
        (None, Some(parent)) => piece_id(&parent.piece),
        _ => over_level(model, layout),
    }
}

fn piece_id(piece: &Piece) -> std::sync::Arc<str> {
    match piece {
        Piece::Row(key) => std::sync::Arc::from(key.as_str()),
        other => std::sync::Arc::from(format!("{other:?}")),
    }
}

fn drawn_facts(model: &BreakdownModel, layout: &BreakdownLayout, s: &Shown, part: Option<std::sync::Arc<str>>, seen: &mut widget_core::tooltip::Seen) {
    let piece = &s.piece;
    let share = match &part {
        Some(part) => Of::field(FACT_PART_SHARE).part(part.clone()),
        None => share_of(drawn_over(model, layout, s)),
    };
    let marks = match &layout.list {
        Some(list) => {
            let Some(row) = list.rows.iter().find(|row| &row.piece == piece) else { return };
            &row.marks
        }
        None if layout.dial.is_some() => &layout.picture,
        None => return,
    };
    let drew = |kind| {
        let id = layout::key(kind, piece);
        marks.iter().any(|m| matches!(m, Mark::Text { key, text, .. } if *key == id && !text.truncated))
    };
    let of = |field: &'static str| match &part {
        Some(part) => Of::field(field).part(part.clone()),
        None => Of::field(field),
    };
    if drew("name") {
        let name = part.as_ref().map_or_else(Of::name, |id| Of::name().part(id.clone()));
        seen.shows(name, s.name.clone());
    }
    if drew("amount") {
        let id = layout::key("said", piece);
        if let Some(Mark::Said { amount, .. }) = marks.iter().find(|m| matches!(m, Mark::Said { key, .. } if *key == id)) {
            seen.shows(of(FACT_AMOUNT), amount.clone());
        }
    }
    if let Some(drawn) = layout::share_drawn(s).filter(|_| drew("share") || drew("arc label")) {
        seen.shows(share, drawn);
    }
}

fn row_seen(model: &BreakdownModel, layout: &BreakdownLayout, s: &Shown) -> widget_core::tooltip::Seen {
    let mut seen = widget_core::tooltip::Seen::new();
    if let Some((piece, centre)) = &layout.centre_seen && *piece == s.piece {
        seen.extend(centre);
    }
    drawn_facts(model, layout, s, None, &mut seen);
    for child in &s.own {
        drawn_facts(model, layout, child, Some(piece_id(&child.piece)), &mut seen);
    }
    seen
}

pub fn tooltip(model: &BreakdownModel, layout: &BreakdownLayout, target: &Piece) -> Option<Tooltip> {
    let anchor = layout.anchor(target);
    let hour = Some(model.hour);
    match target {
        Piece::Whole => {
            let whole = layout::shown_whole(model, &layout.level);
            Some(Tooltip::new(facts::TOTAL, hour, vec![figure_row(model, whole)], anchor))
        }
        Piece::Legend(k) if widget_core::legend_toggle::is_more(k.as_str()) => widget_core::paint::more_tip(layout.more.as_slice(), anchor),
        Piece::Legend(k) => {
            if layout.form == Form::Ring && let Some(piece) = layout::labelled(&layout.level, k.as_str()) {
                let tip = tooltip(model, layout, piece)?;
                return Some(Tooltip { anchor, click: Some(widget_core::tooltip::Click::Hide), ..tip });
            }
            let rows = layout.list.iter().flat_map(|l| &l.rows).flat_map(|r| &r.marks);
            let toggles: Vec<widget_core::paint::LegendEntry> = layout.picture.iter().chain(rows).filter_map(|m| match m { layout::Mark::Toggle { id, hidden, .. } => Some(widget_core::paint::LegendEntry { id: Some(id.clone()), hidden: *hidden, ..widget_core::paint::LegendEntry::default() }), _ => None }).collect();
            widget_core::paint::legend_tip(&toggles, k.as_str(), anchor)
        }
        _ => {
            let Some(s) = layout.shown(target) else {
                return if layout.shows_whole(target) { None } else { super::detail::tooltip(model, layout, target) };
            };
            let seen = row_seen(model, layout, s);
            let mut rows = vec![figure_row(model, &s.value)];
            rows.extend(quantities(model, s));
            for share in shares(model, layout, s) {
                let label = share.name.map_or_else(|| facts::SHARE_OF_TOTAL.to_owned(), |name| format!("{} {name}", facts::SHARE_OF));
                rows.push(TipRow::new(label, TipValue::Figure(share.figure)).about(share.of));
            }
            let mut own: Vec<&Shown> = s.own.iter().filter(|o| o.amount.is_some()).collect();
            own.sort_by(|a, b| b.amount.unwrap_or(0.0).total_cmp(&a.amount.unwrap_or(0.0)));
            let rest: Vec<String> = own.iter().skip(layout.tip_parts)
                .filter(|o| !seen.has(&Of::name().part(piece_id(&o.piece)), &o.name))
                .map(|o| o.name.clone()).collect();
            if let Some(mut at) = s.row {
                let tree = Tree::of(&model.rows);
                while let Some(k) = level::sole(model, &tree, at) {
                    at = k;
                    if let Some(widget_core::TextValue::NotRecorded(_)) = level::name_of(&model.rows, k) {
                        rows.push(TipRow::new(BREAKDOWN, TipValue::NotRecorded));
                        break;
                    }
                }
            }
            for (n, o) in own.into_iter().take(layout.tip_parts).enumerate() {
                let f = facts::figure(&o.value, &model.spec.0.format, false);
                let mut row = TipRow::of(o.name.clone(), &f).about(widget_core::tooltip::Of::field(FACT_AMOUNT).part(piece_id(&o.piece)));
                row.indent = true;
                row.divider = n == 0;
                rows.push(row);
            }
            if !rest.is_empty() {
                rows.push(TipRow { indent: true, ..TipRow::new("", TipValue::List(widget_core::tooltip::Listed::of(rest))) });
            }
            let art = layout::art_of_row(model, s);
            Some(Tooltip::new(s.full.clone(), hour, rows, anchor).art(art).beyond(&seen))
        }
    }
}

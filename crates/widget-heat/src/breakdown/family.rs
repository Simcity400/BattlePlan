use scene_marks::Rect;
use widget_core::list::{ListEvent, ListRules};
use widget_core::tooltip::{TipRow, TipValue, Tooltip};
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
    type Hover = Option<Piece>;

    fn retime(_: &BreakdownModel, _: &BreakdownLayout, hour: i32) -> Option<BreakdownDelta> {
        Some(BreakdownDelta { hour: Some(hour), ..BreakdownDelta::default() })
    }

    fn expanded(state: &mut BreakdownState, on: bool) -> bool {
        std::mem::replace(&mut state.every, on) != on
    }

    fn layout(model: &BreakdownModel, next: Option<&BreakdownModel>, state: &BreakdownState, body: Rect, cx: &Ctx<'_>) -> BreakdownLayout {
        layout::layout(model, next, state, body, cx)
    }

    fn relayout(model: &BreakdownModel, next: Option<&BreakdownModel>, state: &BreakdownState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, Breakdown>) -> BreakdownLayout {
        layout::relayout(model, next, state, body, cx, previous)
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
        let (list, events) = state.list.reduce(input, &layout.rows(), &ListRules::of(cx));
        let mut next = BreakdownState { list, ..state.clone() };
        let mut intents = Vec::new();
        for e in events {
            match e {
                ListEvent::Activate(Piece::Legend(k)) if widget_core::legend_toggle::is_more(k.as_str()) => next.legend_open = !next.legend_open,
                ListEvent::Activate(Piece::Legend(k)) => {
                    let ids = crate::breakdown::mosaic::toggled_ids(&layout.level);
                    intents.extend(widget_core::legend_toggle::intent(&model.spec.0.hidden, &ids, k.as_str()));
                }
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

    fn hover(state: &BreakdownState) -> Option<Piece> {
        state.list.hover.clone()
    }

    fn hovered(state: &BreakdownState, hover: Option<Piece>) -> BreakdownState {
        let mut state = state.clone();
        state.list.hover = hover;
        state
    }

    fn rest(_: &BreakdownModel, _: &BreakdownLayout, _: &Option<Piece>, rest: &widget_core::Rest<Piece>) -> Option<Piece> {
        rest.over.as_ref().map(|h| h.target.clone())
    }

    fn pointed(_model: &BreakdownModel, state: &BreakdownState, layout: &BreakdownLayout) -> Option<Piece> {
        let held = |t: &Option<Piece>| t.clone().filter(|t| !matches!(t, Piece::Legend(_)) && (layout.index.contains_key(t) || layout.anchors.contains_key(t) || *t == Piece::Whole));
        held(&state.list.hover).or_else(|| if state.list.keyboard { held(&state.list.focus) } else { None })
    }

    fn scroll(state: &mut BreakdownState) -> Option<&mut widget_core::Scroll> {
        Some(&mut state.list.scroll)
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
        let anchor = match (layout.form, layout.dial) {
            (crate::breakdown::Form::Ring, Some(d)) if *target != Piece::Whole => d,
            _ => posed.unwrap_or(tip.anchor),
        };
        Some(Tooltip { anchor, ..tip }.shown_at(model.hour))
    }

    fn resting(model: &BreakdownModel, layout: &BreakdownLayout, _: &BreakdownState) -> Option<Piece> {
        Some(Piece::Whole).filter(|whole| tooltip(model, layout, whole).is_some())
    }

    fn natural(model: &BreakdownModel, layout: &BreakdownLayout, _: &BreakdownState) -> Option<widget_core::natural::Natural> {
        (!layout::says_nothing_in(model, layout)).then_some(layout.natural)
    }

    fn foot(model: &BreakdownModel, state: &BreakdownState, cx: &Ctx<'_>) -> widget_core::frame::Foot {
        layout::foot_of(model, state, cx)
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

    fn part_not_recorded(model: &BreakdownModel) -> Option<std::sync::Arc<str>> {
        widget_core::frame::part_not_recorded(std::iter::once(&model.spec.0.whole).chain(model.rows.values()))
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

fn verb_label(model: &BreakdownModel) -> String {
    let spec = &model.spec.0;
    facts::measure_words(spec.unit.as_deref(), &spec.label)
}

fn figure_row(model: &BreakdownModel, v: &Value) -> TipRow {
    let f = facts::figure(v, &model.spec.0.format, false);
    TipRow::of(verb_label(model), &f).strong().about(widget_core::tooltip::Of::field(FACT_AMOUNT))
}

fn share_row(label: String, share: Option<f64>) -> Option<TipRow> {
    share.map(|s| TipRow::new(label, TipValue::Figure(facts::share_text(s))))
}

fn notes(model: &BreakdownModel, s: &Shown) -> Vec<String> {
    let t = &model.rows;
    let mut out = Vec::new();
    if let Some(i) = s.row {
        if let Some(r) = level::name_of(t, i).and_then(|n| facts::partial_name(n).or_else(|| facts::unnamed(n))) {
            out.push(r.to_owned());
        }
        if let Some(n) = level::text_of(t, i, col::NOTE) {
            out.push(n.to_owned());
        }
    }
    if matches!(s.piece, Piece::Unaccounted(_)) {
        out.push(level::UNACCOUNTED_REASON.to_owned());
    }
    out.dedup();
    out
}

fn whole_share(model: &BreakdownModel, s: &Shown) -> Option<f64> {
    let w = level::amount(&model.spec.0.whole).filter(|w| *w > 0.0)?;
    let a = level::amount(&s.value)?;
    (a >= 0.0).then(|| (a / w).min(1.0))
}

fn parent_of<'a>(layout: &'a BreakdownLayout, piece: &Piece) -> Option<&'a Shown> {
    layout.level.parts.iter().find(|p| p.own.iter().any(|o| o.piece == *piece))
}

const BREAKDOWN: &str = "Breakdown";
const FACT_AMOUNT: &str = "amount";
const FACT_SHARE: &str = "share";
const FACT_PART_SHARE: &str = "part share";
const OVER_WHOLE: &str = "whole";
const OVER_LEVEL: &str = "level";

fn share_of(over: impl Into<std::sync::Arc<str>>) -> widget_core::tooltip::Of {
    widget_core::tooltip::Of::field(FACT_SHARE).part(over)
}

fn over_level(model: &BreakdownModel, layout: &BreakdownLayout) -> std::sync::Arc<str> {
    let top = layout.level.parent.is_none() && layout.level.other.is_none();
    let whole = layout.level.base.is_some() && layout.level.base == level::amount(&model.spec.0.whole);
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
    use widget_core::tooltip::Of;
    let piece = &s.piece;
    let share = match &part {
        Some(part) => Of::field(FACT_PART_SHARE).part(part.clone()),
        None => share_of(drawn_over(model, layout, s)),
    };
    let Some(row) = layout.list.as_ref().and_then(|list| list.rows.iter().find(|row| &row.piece == piece)) else { return };
    let drew = |kind| row.marks.iter().any(|m| matches!(m, Mark::Text { key, text, .. } if *key == layout::key(kind, piece) && !text.truncated));
    let amount = row.marks.iter().find_map(|m| match m {
        Mark::Said { amount, .. } => Some(amount.clone()),
        _ => None,
    });
    let of = |field: &'static str| match &part {
        Some(part) => Of::field(field).part(part.clone()),
        None => Of::field(field),
    };
    if drew("name") && part.is_none() {
        seen.shows(Of::name(), s.name.clone());
    }
    if let Some(amount) = amount.filter(|_| drew("amount")) {
        seen.shows(of(FACT_AMOUNT), amount);
    }
    if let Some(drawn) = layout::share_drawn(s).filter(|_| drew("share")) {
        seen.shows(share, drawn);
    }
}

fn row_seen(model: &BreakdownModel, layout: &BreakdownLayout, s: &Shown) -> widget_core::tooltip::Seen {
    let mut seen = widget_core::tooltip::Seen::new();
    drawn_facts(model, layout, s, None, &mut seen);
    for child in &s.own {
        drawn_facts(model, layout, child, Some(piece_id(&child.piece)), &mut seen);
    }
    seen
}

pub fn tooltip(model: &BreakdownModel, layout: &BreakdownLayout, target: &Piece) -> Option<Tooltip> {
    let spec = &model.spec.0;
    let anchor = layout.anchor(target);
    let hour = Some(model.hour);
    match target {
        Piece::Whole => {
            let whole = layout::shown_whole(model, &layout.level);
            Some(Tooltip::new(facts::TOTAL, hour, vec![figure_row(model, whole)], anchor))
        }
        Piece::Legend(k) if widget_core::legend_toggle::is_more(k.as_str()) => widget_core::paint::more_tip(layout.more.as_slice(), anchor),
        Piece::Legend(k) => {
            let toggles: Vec<widget_core::paint::LegendEntry> = layout.picture.iter().filter_map(|m| match m { layout::Mark::Toggle { id, hidden, .. } => Some(widget_core::paint::LegendEntry { id: Some(id.clone()), hidden: *hidden, ..widget_core::paint::LegendEntry::default() }), _ => None }).collect();
            widget_core::paint::legend_tip(&toggles, k.as_str(), anchor)
        }
        _ => {
            let s = layout.shown(target)?;
            let mut rows = vec![figure_row(model, &s.value)];
            if let (Some(label), Some(i)) = (spec.count_label.as_deref(), s.row)
                && let Some(units) = model.rows.column(col::COUNT).and_then(|k| model.rows.cell(i, k).value())
            {
                rows.push(TipRow::of(label, &facts::figure(units, &Format::Integer, false)));
                if let Some(per) = spec.per_unit.as_deref() {
                    let avg = match facts::ratio(&s.value, units, spec.unit.as_deref()) {
                        Some(text) => TipValue::Figure(text),
                        None => TipValue::Text(facts::NOT_RECORDED.to_owned()),
                    };
                    rows.push(TipRow::new(per, avg));
                }
            }
            let within = parent_of(layout, target).map(|p| (p.name.clone(), piece_id(&p.piece), s.within));
            rows.extend(share_row(facts::SHARE_OF_TOTAL.to_owned(), whole_share(model, s)).map(|row| row.about(share_of(OVER_WHOLE))));
            let level_parent = layout.level.parent.map(|p| level::plain_name(&model.rows, p));
            match within {
                Some((name, parent, share)) => rows.extend(share_row(format!("{} {name}", facts::SHARE_OF), share).map(|row| row.about(share_of(parent)))),
                None => {
                    if let Some(name) = level_parent.filter(|_| layout.level.depth > 0 || !layout.level.skipped.is_empty()) {
                        rows.extend(share_row(format!("{} {name}", facts::SHARE_OF), s.share).map(|row| row.about(share_of(over_level(model, layout)))));
                    }
                }
            }
            let mut own: Vec<&Shown> = s.own.iter().filter(|o| o.amount.is_some()).collect();
            own.sort_by(|a, b| b.amount.unwrap_or(0.0).total_cmp(&a.amount.unwrap_or(0.0)));
            let rest: Vec<String> = own.iter().skip(layout.tip_parts).map(|o| o.name.to_string()).collect();
            if let Some(mut at) = s.row {
                let tree = Tree::of(&model.rows);
                while let Some(k) = level::sole(model, &tree, at) {
                    at = k;
                    if let Some(widget_core::TextValue::NotRecorded(why)) = level::name_of(&model.rows, k) {
                        rows.push(TipRow::new(BREAKDOWN, TipValue::NotRecorded(why.clone())));
                        break;
                    }
                }
            }
            for (n, o) in own.into_iter().take(layout.tip_parts).enumerate() {
                let f = facts::figure(&o.value, &spec.format, false);
                let mut row = TipRow::of(o.name.clone(), &f).about(widget_core::tooltip::Of::field(FACT_AMOUNT).part(piece_id(&o.piece)));
                row.indent = true;
                row.divider = n == 0;
                rows.push(row);
            }
            if !rest.is_empty() {
                rows.push(TipRow { indent: true, ..TipRow::new("", TipValue::List(widget_core::tooltip::Listed::of(rest))) });
            }
            let said = notes(model, s);
            let art = layout::art_of_row(model, s);
            let note = (!said.is_empty()).then(|| said.join("\n"));
            Some(Tooltip::new(s.full.clone(), hour, rows, anchor).art(art).note(note).beyond(&row_seen(model, layout, s)))
        }
    }
}

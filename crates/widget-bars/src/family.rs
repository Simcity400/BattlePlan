use std::sync::Arc;

use scene_marks::Rect;
use widget_core::list::{ListEvent, ListRules};
use widget_core::model::Cell;
use widget_core::paint::{Pattern, Swatch};
use widget_core::tooltip::{TipRow, TipValue, Tooltip};
use widget_core::{Ctx, Drawn, Family, Input, Intent, Out, Previous, TextValue};

use crate::facts;
use crate::layout::{self, BarTarget, BarsLayout, BarsState, Mark, Side, cell, name_of};
use crate::marks;
use crate::model::BarsModel;

pub struct Bars;

impl Family for Bars {
    type Model = BarsModel;
    type State = BarsState;
    type Layout = BarsLayout;
    type Target = BarTarget;
    type Hover = Option<BarTarget>;

    fn retime(_: &BarsModel, _: &BarsLayout, hour: i32) -> Option<crate::model::BarsDelta> {
        Some(crate::model::BarsDelta { hour: Some(hour), ..crate::model::BarsDelta::default() })
    }

    fn layout(model: &BarsModel, next: Option<&BarsModel>, state: &BarsState, body: Rect, cx: &Ctx<'_>) -> BarsLayout {
        layout::layout(model, next, state, body, cx)
    }

    fn relayout(model: &BarsModel, next: Option<&BarsModel>, state: &BarsState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, Bars>) -> BarsLayout {
        layout::relayout(model, next, state, body, cx, previous)
    }

    fn marks(model: &BarsModel, layout: &BarsLayout, state: &BarsState, cx: &Ctx<'_>, out: &mut Out<BarTarget>) {
        marks::marks(model, layout, state, cx, out);
    }

    fn reduce(model: &BarsModel, layout: &BarsLayout, state: &BarsState, input: &Input<BarTarget>, cx: &Ctx<'_>) -> (BarsState, Vec<Intent>) {
        let (mut list, events) = state.list.reduce(input, &layout.rows(model), &ListRules::of(cx));
        if matches!(list.focus, Some(BarTarget::Head(_) | BarTarget::Legend(_) | BarTarget::Caption)) {
            list.focus.clone_from(&state.list.focus);
        }
        let mut sort = state.sort;
        let mut legend_open = state.legend_open;
        let mut intents = Vec::new();
        for e in events {
            match e {
                ListEvent::Activate(BarTarget::Head(head)) => {
                    sort = layout::sort_after_click(&model.spec.0, &BarsState { list: state.list.clone(), sort, legend_open }, head);
                }
                ListEvent::Activate(BarTarget::Legend(id)) if widget_core::legend_toggle::is_more(&id) => legend_open = !legend_open,
                ListEvent::Activate(BarTarget::Legend(id)) => {
                    let ids = layout.legend.as_ref().map(|(_, entries)| widget_core::legend_toggle::ids(entries)).unwrap_or_default();
                    intents.extend(widget_core::legend_toggle::intent(&model.spec.0.hidden, &ids, &id));
                }
                ListEvent::Activate(BarTarget::Part(_, part)) if drill_of(model, &part).is_some() => {
                    if let Some(into) = drill_of(model, &part) {
                        intents.push(Intent::Drill(into.clone()));
                    }
                }
                ListEvent::Activate(target) => {
                    let Some(i) = target.row().and_then(|row| model.rows.position(row)) else { continue };
                    let facing = match &target {
                        BarTarget::Opponent(_, Some(facing)) => Some(facing),
                        _ => None,
                    };
                    intents.extend(act(model, &layout.cols, i, cx).map(|act| act.intent(model, &layout.cols, i, facing)));
                }
                ListEvent::Menu => intents.push(Intent::Control(widget_core::FrameControl::Menu)),
            }
        }
        (BarsState { list, sort, legend_open }, intents)
    }

    fn natural(_: &BarsModel, layout: &BarsLayout, _: &BarsState) -> Option<widget_core::natural::Natural> {
        Some(layout.natural)
    }

    fn foot(model: &BarsModel, _: &BarsState, _: &Ctx<'_>) -> widget_core::frame::Foot {
        layout::foot(model)
    }

    fn in_view(model: &BarsModel, _: &BarsState, layout: &BarsLayout) -> Option<widget_core::frame::Foot> {
        (layout.grown.is_some() || layout.axis_unit.is_some()).then(|| layout::foot_drawing(model, layout.grown, layout.axis_unit.is_some()))
    }

    fn drawn_view(_: &BarsModel, layout: &BarsLayout) -> Option<widget_core::frame::ViewDrawn> {
        layout.grown.map(|n| widget_core::frame::ViewDrawn { view: None, refused: Vec::new(), shown: Some(n) })
    }

    fn part_not_recorded(model: &BarsModel) -> Option<std::sync::Arc<str>> {
        layout::part_not_recorded(model)
    }

    fn not_recorded(model: &BarsModel) -> Option<std::sync::Arc<str>> {
        layout::not_recorded(model)
    }

    fn stops(_: &BarsModel, layout: &BarsLayout) -> Vec<(BarTarget, Rect)> {
        layout.legend_stops.clone()
    }

    fn empty(_: &BarsModel, layout: &BarsLayout) -> bool {
        layout.visible.is_empty()
    }

    fn drillable(model: &BarsModel) -> Option<&widget_core::Drillable> {
        model.spec.0.drill.as_ref()
    }

    fn kept(model: &BarsModel) -> Option<(i32, &widget_core::drill::Kept)> {
        model.spec.0.kept.as_ref().map(|k| (model.hour, k))
    }

    fn hover(state: &BarsState) -> Option<BarTarget> {
        state.list.hover.clone()
    }

    fn hovered(state: &BarsState, hover: Option<BarTarget>) -> BarsState {
        let mut state = state.clone();
        state.list.hover = hover;
        state
    }

    fn rest(_: &BarsModel, _: &BarsLayout, _: &Option<BarTarget>, rest: &widget_core::Rest<BarTarget>) -> Option<BarTarget> {
        rest.over.as_ref().map(|h| h.target.clone())
    }

    fn pointed(model: &BarsModel, state: &BarsState, layout: &BarsLayout) -> Option<BarTarget> {
        state.list.pointed(&layout.rows(model))
    }

    fn scroll(state: &mut BarsState) -> Option<&mut widget_core::Scroll> {
        Some(&mut state.list.scroll)
    }

    fn settle(model: &BarsModel, layout: &BarsLayout, state: &BarsState) -> BarsState {
        BarsState { list: state.list.settled(&layout.rows(model)), sort: state.sort, legend_open: state.legend_open }
    }

    fn tooltip(model: &BarsModel, layout: &BarsLayout, target: &BarTarget, posed: Option<Rect>) -> Option<Tooltip> {
        tooltip(model, layout, target).map(|t| Tooltip { anchor: posed.unwrap_or(t.anchor), ..t })
    }

    fn resting(model: &BarsModel, layout: &BarsLayout, _: &BarsState) -> Option<BarTarget> {
        let followed = model.spec.0.followed.clone().filter(|key| layout.visible.iter().any(|p| p.key == *key));
        followed.into_iter().chain(layout.visible.iter().map(|p| p.key.clone())).map(BarTarget::Row).find(|target| tooltip(model, layout, target).is_some_and(|tip| tip.adds()))
    }

    fn drawn(model: &BarsModel, layout: &BarsLayout) -> Vec<Drawn> {
        let spec = &model.spec.0;
        let list = spec.caption.as_ref().filter(|_| layout.caption.is_some()).map(|c| Drawn { subject: Arc::from(""), fact: "caption".into(), shown: widget_core::Shown::of(name_of(c).look) });
        let info = layout.info.as_ref().map(|_| Drawn { subject: Arc::from(""), fact: "information".into(), shown: widget_core::Shown::Exact });
        layout
            .visible
            .iter()
            .filter(|p| !p.section)
            .flat_map(|p| {
                p.marks.iter().filter_map(move |m| match m {
                    Mark::Shown { field, shown } => Some(Drawn { subject: p.key.0.clone(), fact: field.name(), shown: *shown }),
                    _ => None,
                })
            })
            .chain(list)
            .chain(info)
            .collect()
    }
}

fn drill_of<'m>(model: &'m BarsModel, part: &str) -> Option<&'m widget_core::drill::Into> {
    let drill = model.spec.0.drill.as_ref()?;
    drill.part(part).or_else(|| part.strip_prefix(crate::model::col::PART).and_then(|key| drill.part(key)))
}

pub(crate) enum Act<'m> {
    Drill(&'m widget_core::drill::Into),
    Detail(&'m str),
    History { view: &'m str, option: &'m str, tag: &'m str },
}

pub(crate) fn act<'m>(model: &'m BarsModel, cols: &layout::Cols, i: usize, cx: &Ctx<'m>) -> Option<Act<'m>> {
    let t = &model.rows;
    if let Some(into) = drill_of(model, t.rows()[i].key.as_str()) {
        return Some(Act::Drill(into));
    }
    if let Some(detail) = cell(t, i, cols.action).text().and_then(TextValue::text).filter(|detail| cx.offers(detail.as_str())) {
        return Some(Act::Detail(detail.as_str()));
    }
    let (view, option) = cx.country_history?;
    let tag = cell(t, i, cols.country).text().and_then(TextValue::text)?.as_str();
    Some(Act::History { view, option, tag })
}

impl Act<'_> {
    fn intent(&self, model: &BarsModel, cols: &layout::Cols, i: usize, facing: Option<&widget_core::model::RowKey>) -> Intent {
        let row = &model.rows.rows()[i].key;
        match *self {
            Act::Drill(into) => Intent::Drill(into.clone()),
            Act::Detail(detail) => Intent::OpenDetail(widget_core::family::Open::new(detail, facing.unwrap_or(row).0.clone())),
            Act::History { view, option, tag } => {
                let name: Arc<str> = cell(&model.rows, i, cols.name).text().and_then(TextValue::text).map_or(tag, |name| name.as_str()).into();
                Intent::Drill(widget_core::drill::Into {
                    ids: vec![Arc::from(format!("{}{tag}", widget_core::drill::COUNTRY))],
                    name: Arc::clone(&name),
                    title: name,
                    view: Some(widget_core::drill::Sibling::new(view, &[(option, tag)])),
                })
            }
        }
    }
}

pub fn tooltip(model: &BarsModel, l: &BarsLayout, target: &BarTarget) -> Option<Tooltip> {
    if let BarTarget::Legend(id) = target {
        return l.legend.as_ref().and_then(|(rect, entries)| widget_core::paint::legend_tip(entries, id, l.legend_stops.iter().find(|(t, _)| t == target).map_or(*rect, |(_, r)| *r)));
    }
    if let BarTarget::Head(which) = target {
        return l.heads.iter().find(|h| h.head == Some(*which) && !h.whole).map(|h| Tooltip::new(h.name.clone(), None, Vec::new(), h.rect));
    }
    if *target == BarTarget::Caption {
        let spec = &model.spec.0;
        let (rect, _) = l.caption.zip(l.caption_text.as_ref().filter(|c| c.cut))?;
        let title = spec.caption.as_ref().map(|c| name_of(c).drawn).unwrap_or_default();
        return Some(Tooltip::new(title, Some(model.hour), Vec::new(), rect).note(spec.caption_right.as_deref().map(str::to_owned)));
    }
    let t = &model.rows;
    let c = &l.cols;
    let key = target.row()?;
    let i = t.position(key)?;
    if !matches!(cell(t, i, c.section), Cell::Empty) {
        return None;
    }
    let mut facts = facts::compose(t, c, &model.spec.0, i);
    let placed = l.placed(key);
    facts.art = placed.and_then(|p| p.art.clone());
    facts.opp_art = placed.and_then(|p| p.opp_art.clone());
    let anchor = l.index_of(model, key).map_or(l.body, |r| l.row_rect(r));
    let readout = model.spec.0.readout_header.as_deref().or_else(|| c.readout.map(|k| &*t.columns()[k].label)).unwrap_or_default();
    let active_part = match target {
        BarTarget::Row(_) => facts.leading_part(),
        BarTarget::Part(_, part) => Some(part),
        _ => None,
    };
    let lit = |about: &facts::About| match (about, target) {
        (facts::About::Part(k), _) => active_part == Some(k),
        (facts::About::Side(s), BarTarget::Side(_, side)) => s == side,
        _ => false,
    };
    let mut rows: Vec<TipRow> = facts
        .tip_rows(matches!(target, BarTarget::Opponent(..)), readout)
        .into_iter()
        .map(|(about, row)| {
            let row = match &about {
                facts::About::Part(k) => {
                    let art = model.spec.0.part_art.iter().find(|(key, _)| key == k).map(|(_, art)| art.clone());
                    match facts.part_paint(k) {
                        Some(paint) => row.swatch(Swatch::Paint(paint, c.part_pattern(&model.spec.0, k))).art(art.filter(|a| a.is_flag())),
                        None => row.art(art),
                    }
                }
                facts::About::Side(side) if model.spec.0.form == crate::model::Form::Paired => {
                    row.swatch(if *side == Side::Left { layout::SWATCH_LEFT } else { layout::SWATCH_RIGHT })
                }
                facts::About::Side(side) => {
                    let colour = placed.and_then(|p| p.marks.iter().find_map(|mark| match mark {
                        Mark::Bar { colour, .. } | Mark::Outline { colour, .. } => Some(*colour),
                        _ => None,
                    }));
                    let pattern = if *side == Side::Left { Pattern::Outlined } else { Pattern::Solid };
                    match colour {
                        Some(ink) => row.swatch(Swatch::Legend(ink, pattern)),
                        None => row,
                    }
                }
                facts::About::Row => row,
            };
            if lit(&about) { row.strong() } else { row }
        })
        .collect();
    if let BarTarget::Part(_, part) = target
        && !rows.iter().any(|r| r.strong)
        && let Some((_, label)) = placed.and_then(|p| p.entering.iter().find(|(k, _)| k == part))
    {
        rows.push(TipRow::new(&**label, TipValue::NotRecorded(layout::ENTERING.into())).strong());
    }
    rows.extend(facts::fact_rows(t, i));
    let name = match (&facts.shape, target) {
        (facts::Shape::Split { theirs: Some((name, _)), .. }, BarTarget::Opponent(..)) => *name,
        _ => facts.name,
    };
    if let Some(k) = c.status
        && let Cell::Text(status) = cell(t, i, Some(k))
    {
        rows.insert(0, facts::status_row(&t.columns()[k].label, status));
    }
    if let Some(TextValue::Pending(reason)) = name {
        rows.insert(0, TipRow::new("Name", TipValue::Pending(reason.clone())));
    }
    let title = name.map(name_of).map(|f| f.drawn).unwrap_or_default();
    let note = model.spec.0.caption.as_ref().filter(|_| !l.caption_text.as_ref().is_some_and(|c| !c.cut)).map(|c| name_of(c).spoken);
    let flag = |art| cell(t, i, art).art().filter(|a| a.is_flag());
    let (main, pair) = match target {
        BarTarget::Opponent(..) => (flag(c.opp_art), None),
        _ if model.spec.0.form == crate::model::Form::Race => (flag(c.art), flag(c.opp_art)),
        _ => (flag(c.art), None),
    };
    let seen = placed.map_or_else(widget_core::tooltip::Seen::new, |p| seen(p, &title, cell(t, i, c.rank).int(), facts.readout.printed())).at(model.hour);
    Some(Tooltip::new(title, Some(model.hour), rows, anchor).pictures(main, pair).note(note).beyond(&seen))
}

fn seen(p: &layout::Placed, title: &str, rank: Option<i64>, readout: Option<String>) -> widget_core::tooltip::Seen {
    use crate::facts::{READOUT, RANK, fact};
    let shows = |field: layout::Field| p.marks.iter().any(|m| matches!(m, Mark::Shown { field: f, shown: widget_core::Shown::Exact } if *f == field));
    let whole = !p.marks.iter().any(|m| matches!(m, Mark::Text { text, .. } if text.truncated));
    let shares = p.marks.iter().any(|m| matches!(m, Mark::Shown { field: layout::Field::Share(_), .. }));
    let mut seen = widget_core::tooltip::Seen::new();
    if whole && !shares {
        seen.extend(&p.printed);
    }
    seen.extend(&p.said);
    if whole && shows(layout::Field::Name) {
        seen.shows(widget_core::tooltip::Of::name(), title);
    }
    if let Some(n) = rank.filter(|_| shows(layout::Field::Rank)) {
        seen.shows(fact(RANK), n.to_string());
        seen.shows(fact(RANK), format!("={n}"));
    }
    if let Some(readout) = readout.filter(|_| whole && shows(layout::Field::Readout)) {
        seen.shows(fact(READOUT), readout);
    }
    seen
}

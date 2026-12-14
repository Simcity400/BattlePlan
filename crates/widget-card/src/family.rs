use std::sync::Arc;

use scene_marks::Rect;
use widget_core::list::{ListEvent, ListRules};
use widget_core::tooltip::{TipRow, TipValue, Tooltip};
use widget_core::{Ctx, Drawn, Family, Input, Intent, Out, Previous};

use crate::draw::reading;
use crate::facts::{Meters, RowFacts, compose, detail_of, hero, shown_text, text_of};
use crate::model::RowKind;
use crate::layout::{self, CardLayout, CardState, CardTarget};
use crate::marks;
use crate::model::CardModel;

pub struct Card;

pub const HEAD: &str = "head";

pub fn hero_subject(key: &str) -> Arc<str> {
    Arc::from(format!("{HEAD}:{key}"))
}

impl Family for Card {
    type Model = CardModel;
    type State = CardState;
    type Layout = CardLayout;
    type Target = CardTarget;
    type Hover = Option<CardTarget>;

    fn expanded(state: &mut CardState, on: bool) -> bool {
        std::mem::replace(&mut state.every, on) != on
    }

    fn foot(model: &CardModel, _: &CardState, _: &Ctx<'_>) -> widget_core::frame::Foot {
        let cols = crate::facts::Cols::of(&model.rows);
        let meter_cols = crate::meter::Cols::of(&model.meters.rows);
        let meters = Meters { model: &model.meters, cols: &meter_cols };
        let scope = layout::sole_section(model, &cols).and_then(|i| match compose(&model.rows, &cols, i, &meters) {
            RowFacts::Section(s) => {
                let title = text_of(s.title, "Title").drawn;
                Some(widget_core::frame::Scope { text: s.count.map_or_else(|| title.clone(), |c| format!("{} {title}", text_of(c, "Count").drawn)), note: None })
            }
            _ => None,
        });
        widget_core::frame::Foot { scope, ..widget_core::frame::Foot::default() }
    }

    fn retime(_: &CardModel, _: &CardLayout, hour: i32) -> Option<crate::model::CardDelta> {
        Some(crate::model::CardDelta { hour: Some(hour), meters: crate::meter::MeterDelta { hour: Some(hour), ..crate::meter::MeterDelta::default() }, ..crate::model::CardDelta::default() })
    }

    fn layout(model: &CardModel, next: Option<&CardModel>, state: &CardState, body: Rect, cx: &Ctx<'_>) -> CardLayout {
        layout::layout(model, next, state, body, cx)
    }

    fn relayout(model: &CardModel, next: Option<&CardModel>, state: &CardState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, Card>) -> CardLayout {
        layout::relayout(model, next, state, body, cx, previous)
    }

    fn marks(model: &CardModel, layout: &CardLayout, state: &CardState, cx: &Ctx<'_>, out: &mut Out<CardTarget>) {
        marks::marks(model, layout, state, cx, out);
    }

    fn reduce(model: &CardModel, layout: &CardLayout, state: &CardState, input: &Input<CardTarget>, cx: &Ctx<'_>) -> (CardState, Vec<Intent>) {
        let (list, events) = state.list.reduce(input, &layout.rows(model), &ListRules::of(cx));
        let mut folded = state.folded.clone();
        let mut intents = Vec::new();
        for e in events {
            match e {
                ListEvent::Activate(CardTarget::Row(key)) => {
                    let Some(i) = model.rows.position(&key) else { continue };
                    if crate::facts::kind(&model.rows, &layout.cols, i) == RowKind::Section {
                        folded = CardState { list: state.list.clone(), folded, every: state.every }.toggled(&key).folded;
                        continue;
                    }
                    let meters = Meters { model: &model.meters, cols: &layout.meter_cols };
                    let facts = compose(&model.rows, &layout.cols, i, &meters);
                    if let Some(detail) = detail_of(&facts).filter(|detail| cx.offers(detail.as_str())) {
                        intents.push(Intent::OpenDetail(widget_core::family::Open::new(detail.as_str(), key.0)));
                    }
                }
                ListEvent::Activate(CardTarget::Hero(_)) => {}
                ListEvent::Menu => intents.push(Intent::Control(widget_core::FrameControl::Menu)),
            }
        }
        (CardState { list, folded, every: state.every }, intents)
    }

    fn hover(state: &CardState) -> Option<CardTarget> {
        state.list.hover.clone()
    }

    fn hovered(state: &CardState, hover: Option<CardTarget>) -> CardState {
        let mut state = state.clone();
        state.list.hover = hover;
        state
    }

    fn rest(_: &CardModel, _: &CardLayout, _: &Option<CardTarget>, rest: &widget_core::Rest<CardTarget>) -> Option<CardTarget> {
        rest.over.as_ref().map(|h| h.target.clone())
    }

    fn pointed(model: &CardModel, state: &CardState, layout: &CardLayout) -> Option<CardTarget> {
        state.list.pointed(&layout.rows(model))
    }

    fn scroll(state: &mut CardState) -> Option<&mut widget_core::Scroll> {
        Some(&mut state.list.scroll)
    }

    fn settle(model: &CardModel, layout: &CardLayout, state: &CardState) -> CardState {
        CardState { list: state.list.settled(&layout.rows(model)), folded: state.folded.clone(), every: state.every }
    }

    fn natural(model: &CardModel, layout: &CardLayout, _: &CardState) -> Option<widget_core::natural::Natural> {
        (!crate::marks::says_nothing(model, layout)).then_some(layout.natural)
    }

    fn part_not_recorded(model: &CardModel) -> Option<std::sync::Arc<str>> {
        let head = model.head.entries().filter_map(|(_, cell)| cell.value());
        widget_core::frame::part_not_recorded(head.chain(model.rows.values()).chain(model.meters.rows.values()))
    }

    fn not_recorded(model: &CardModel) -> Option<std::sync::Arc<str>> {
        use crate::model::col;
        let keys = model.rows.columns();
        let items = |cells: &[widget_core::model::Cell]| keys.iter().zip(cells).any(|(column, cell)| column.key.starts_with(col::ITEM) && *cell != widget_core::model::Cell::Empty);
        let drawn = model.rows.rows().iter().flat_map(|row| {
            let listed = items(&row.cells);
            keys.iter().zip(row.cells.iter()).filter(move |(column, _)| ![col::DETAIL, col::TIP].contains(&&*column.key) && (&*column.key != col::NONE || !listed)).map(|(_, cell)| cell)
        });
        let head = model.head.entries().map(|(_, cell)| cell);
        let meters = model.meters.rows.rows().iter().flat_map(|row| row.cells.iter());
        dashes(head.chain(drawn).chain(meters))
    }

    fn drawn(_model: &CardModel, layout: &CardLayout) -> Vec<Drawn> {
        let mut all = Vec::new();
        if layout.head.flag.is_some() {
            all.extend(reading(&Arc::from(HEAD), &layout.head.flag_marks));
        }
        for h in &layout.head.heroes {
            all.extend(reading(&hero_subject(&h.key), &h.drawn.marks));
        }
        for p in &layout.visible {
            all.extend(reading(&p.key.0, &p.marks));
        }
        all
    }

    fn tooltip(model: &CardModel, layout: &CardLayout, target: &CardTarget, posed: Option<Rect>) -> Option<Tooltip> {
        tooltip(model, layout, target).map(|t| Tooltip { anchor: posed.unwrap_or(t.anchor), ..t })
    }

    fn resting(model: &CardModel, layout: &CardLayout, _: &CardState) -> Option<CardTarget> {
        layout.visible.iter().map(|p| CardTarget::Row(p.key.clone())).find(|target| tooltip(model, layout, target).is_some_and(|tip| tip.adds()))
    }
}

fn whole(marks: &[crate::draw::Mark]) -> bool {
    !marks.iter().any(|m| matches!(m, crate::draw::Mark::Text { text, .. } if text.truncated || text.glyphs.is_empty()))
}

pub(crate) fn dashes<'a>(cells: impl IntoIterator<Item = &'a widget_core::model::Cell>) -> Option<std::sync::Arc<str>> {
    let mut reasons: Vec<&widget_core::value::Reason> = Vec::new();
    for cell in cells {
        let reason = match cell {
            widget_core::model::Cell::Value(widget_core::Value::NotRecorded(reason)) | widget_core::model::Cell::Text(widget_core::TextValue::NotRecorded(reason)) => reason,
            _ => continue,
        };
        if !reasons.contains(&reason) {
            reasons.push(reason);
        }
    }
    (!reasons.is_empty()).then(|| reasons.iter().map(|r| r.as_str()).collect::<Vec<_>>().join("\n").into())
}

pub fn tooltip(model: &CardModel, l: &CardLayout, target: &CardTarget) -> Option<Tooltip> {
    match target {
        CardTarget::Hero(key) => {
            let spec = &model.spec.0;
            let h = spec.heroes.iter().find(|h| &h.key == key)?;
            let facts = hero(spec, &model.head, h);
            let hour = (facts.look == crate::model::HeroLook::Figure).then_some(model.hour);
            let mut rows = facts.tip_rows();
            rows.extend(crate::facts::tip_rows(&model.tips, &crate::model::tip::hero(key)));
            let tip = Tooltip::new(facts.title(), hour, rows, l.hero_rect(key)?).art(facts.art.cloned());
            Some(match l.head.heroes.iter().find(|h| &h.key == key).filter(|h| whole(&h.drawn.marks)) {
                Some(h) => tip.beyond(&widget_core::tooltip::Seen::of([h.drawn.spoken.name.as_str(), h.drawn.spoken.printed.as_str(), facts.label]).at(model.hour)),
                None => tip,
            })
        }
        CardTarget::Row(key) => {
            let i = model.rows.position(key)?;
            let meters = Meters { model: &model.meters, cols: &l.meter_cols };
            let unshown = l.placed(key).map(|p| p.unshown.clone()).unwrap_or_default();
            let anchor = l.row_rect(i);
            let (title, rows, note, art, sub, exact) = match compose(&model.rows, &l.cols, i, &meters) {
                RowFacts::Section(_) => return None,
                RowFacts::Item(mut item) => {
                    item.unshown = unshown;
                    let exact = match item.date {
                        Some(widget_models::card::facts::DateFact::Hour(hour)) => Some(hour),
                        _ => None,
                    };
                    let note = item.tip.filter(|_| !l.geo.notes).map(|s| text_of(s, "Description").spoken);
                    let sub = item.sub.map(|s| text_of(s, "Detail").drawn);
                    let art = item.flag.or(item.art).cloned();
                    let row = item.look == crate::model::ItemLook::Row;
                    let drawn = |label: &str| match label {
                        "Date" => row && l.geo.date_w > 0.0 && !l.geo.date_short,
                        "Place" => row && l.geo.place,
                        "State" => row && l.geo.state_w > 0.0,
                        _ => false,
                    };
                    let mut rows = item.tip_rows();
                    rows.retain(|r| !(drawn(&r.label) && matches!(r.value, TipValue::Text(_) | TipValue::Figure(_))));
                    (text_of(item.title, "Name").drawn, rows, note, art, sub, exact)
                }
                RowFacts::List(list) => (list.label(), list.tip_rows(), None, None, None, None),
                RowFacts::Meter(mut m) => {
                    m.meter.unshown = unshown.iter().map(|(_, a)| a.clone()).collect();
                    let mut rows = m.meter.tip_rows();
                    if let Some(f) = m.meter.name.map(|n| text_of(n, "Name")).filter(|f| f.look.is_missing() || f.reason.is_some()) {
                        rows.insert(0, TipRow::of("Name", &f));
                    }
                    let title = m.meter.name.map(|n| text_of(n, "Name").drawn).or_else(|| m.gutter.map(|g| text_of(g, "Label").drawn)).unwrap_or_default();
                    let note = m.meter.sub.map(|s| text_of(s, "Detail").spoken);
                    if let Some(g) = m.gutter {
                        rows.insert(0, TipRow::new("Label", shown_text(g, "Label")));
                    }
                    (title, rows, None, m.meter.picture.cloned(), note, None)
                }
            };
            let mut rows = rows;
            rows.extend(crate::facts::tip_rows(&model.tips, key.as_str()));
            let sub = sub.or(note);
            let hour = exact.filter(|_| rows.is_empty() && sub.is_none());
            let tip = Tooltip::new(title, hour, rows, anchor).art(art).sub(sub);
            Some(match l.placed(key).filter(|p| whole(&p.marks)) {
                Some(p) => tip.beyond(&widget_core::tooltip::Seen::of([p.spoken.name.as_str(), p.spoken.printed.as_str()])),
                None => tip,
            })
        }
    }
}

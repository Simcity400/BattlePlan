use widget_core::Resolve;
use std::collections::BTreeMap;

use widget_core::model::{Paint, RowKey};
use widget_core::series::{Dealt, SeriesColours};

use crate::facts::name_of;
use crate::model::{Form, Role, TimeChartModel};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paints {
    lines: BTreeMap<RowKey, (Paint, u8)>,
    layers: Dealt<String>,
}

fn srgb(c: scene_marks::Color) -> scene_style::Srgb8 {
    scene_style::Srgb8::new(c.r(), c.g(), c.b())
}

impl Paints {
    pub fn of(model: &TimeChartModel, tokens: &scene_style::Tokens) -> Self {
        let paired = |k: &RowKey| model.spec().form == Form::Lines && matches!(model.role(k), Role::Comparison | Role::Ceiling);
        let mut lines = BTreeMap::new();
        let mut waiting: Vec<(RowKey, Paint, u8)> = model.keys().filter(|k| !matches!(model.role(k), Role::Tail | Role::Part) && !paired(k)).map(|k| (k.clone(), model.paint(k), model.stroke(k))).collect();
        while let Some(stroke) = waiting.iter().map(|(.., s)| *s).min() {
            let (here, later): (Vec<_>, Vec<_>) = waiting.into_iter().partition(|(.., s)| *s == stroke);
            let dealt = SeriesColours::new(tokens).deal(here.iter().map(|(k, p, _)| (k.clone(), *p)));
            let none_held = here.iter().all(|(k, p, _)| dealt.paint(k, *p).is_none());
            waiting = later;
            let mut kept: Vec<scene_style::Srgb8> = Vec::new();
            for (k, p, _) in here {
                match dealt.paint(&k, p) {
                    Some(drawn @ Paint::Recorded(_)) if kept.iter().any(|&c| !scene_style::series_apart(c, srgb(drawn.resolve(tokens)))) => waiting.push((k, p, stroke.saturating_add(1))),
                    Some(drawn) => {
                        kept.push(srgb(drawn.resolve(tokens)));
                        lines.insert(k, (drawn, stroke));
                    }
                    None if none_held => {
                        lines.insert(k, (p, stroke));
                    }
                    None => waiting.push((k, p, stroke.saturating_add(1))),
                }
            }
        }
        for k in model.keys().filter(|k| paired(k)) {
            let own = model.paint(k);
            let partner = model.keys().find(|p| !paired(p) && model.role(p) != Role::Tail && model.paint(p) == own).and_then(|p| lines.get(p)).map_or(own, |(drawn, _)| *drawn);
            lines.insert(k.clone(), (partner, model.stroke(k)));
        }
        let layers = SeriesColours::new(tokens).deal(model.keys().filter(|k| model.role(k) == Role::Part).map(|k| (name_of(model.name(k)).drawn, model.paint(k))));
        Paints { lines, layers }
    }

    pub fn line(&self, model: &TimeChartModel, key: &RowKey) -> Paint {
        self.lines.get(key).map_or_else(|| model.paint(key), |(p, _)| *p)
    }

    pub fn stroke(&self, model: &TimeChartModel, key: &RowKey) -> u8 {
        self.lines.get(key).map_or_else(|| model.stroke(key), |(_, s)| *s)
    }

    pub fn layers<T>(&self, named: Vec<(String, Paint, T)>, count: usize, other: Paint) -> Vec<(String, Paint, Vec<T>)> {
        let named: Vec<(String, Option<Paint>, T)> = named.into_iter().map(|(name, paint, t)| (name.clone(), self.layers.paint(&name, paint), t)).collect();
        let held = named.iter().filter(|(_, p, _)| p.is_some()).count();
        let keep = if held == named.len() && held <= count + 1 { held } else { count.min(held) };
        let mut out: Vec<(String, Paint, Vec<T>)> = Vec::with_capacity(keep + 1);
        let mut rest = Vec::new();
        for (name, paint, t) in named {
            match paint {
                Some(paint) if out.len() < keep => out.push((name, paint, vec![t])),
                _ => rest.push(t),
            }
        }
        if !rest.is_empty() {
            out.push((crate::panels::OTHER.to_owned(), other, rest));
        }
        out
    }
}

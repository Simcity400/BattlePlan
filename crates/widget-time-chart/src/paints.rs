use std::collections::BTreeMap;
use widget_core::hash::HashMap;

use widget_core::Ctx;
use widget_core::model::{Paint, RowKey};
use widget_core::paint::{Pattern, Swatch, softened};
use widget_core::series::{Dealt, SeriesColours};

use crate::facts::name_of;
use crate::model::{Form, Role, TimeChartModel};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paints {
    lines: BTreeMap<RowKey, Swatch>,
    layers: Dealt<String>,
    pub paired: bool,
}

impl Paints {
    pub fn of(model: &TimeChartModel, cx: &Ctx<'_>) -> Self {
        let paired = model.spec().form == Form::Lines
            && model.listed().any(|k| matches!(model.role(k), Role::Comparison | Role::Ceiling))
            && model.listed().any(|k| model.role(k) == Role::Primary);
        let pattern = if paired { Pattern::Stroke } else { Pattern::Solid };
        let base = model.listed().filter(|k| match model.role(k) {
            Role::Primary => true,
            Role::Comparison | Role::Ceiling => !paired,
            Role::Tail | Role::Part => false,
        });
        let held = |k: &&RowKey| !matches!(model.answer(k, model.hour()), None | Some(crate::model::Answer::Absent { .. }));
        let mut book = SeriesColours::new(cx.tokens);
        let mut dealt = book.deal(base.clone().filter(held).map(|k| (k, model.paint(k))));
        dealt.extend(book.deal(base.clone().filter(|k| !held(k)).map(|k| (k, model.paint(k)))));
        let mut lines = BTreeMap::new();
        let mut partners = HashMap::default();
        for k in base {
            let own = model.paint(k);
            let colour = softened(dealt.paint(&k, own).unwrap_or(own), model.spec().soft, cx);
            if paired {
                partners.entry((own, model.art(k))).or_insert(colour);
            }
            lines.insert(k.clone(), Swatch::Legend(colour, pattern));
        }
        for k in model.listed() {
            let swatch = match model.role(k) {
                Role::Comparison | Role::Ceiling if paired => {
                    let own = model.paint(k);
                    let colour = partners.get(&(own, model.art(k))).copied().unwrap_or_else(|| softened(own, model.spec().soft, cx));
                    Swatch::Legend(colour, Pattern::Dashed)
                }
                Role::Tail => Swatch::Legend(cx.ink(cx.styles.time_chart.tail_mark), Pattern::Solid),
                _ => continue,
            };
            lines.insert(k.clone(), swatch);
        }
        let layers = SeriesColours::new(cx.tokens).deal(model.keys().filter(|k| model.role(k) == Role::Part).map(|k| (name_of(model.name(k)).drawn, model.paint(k))));
        Paints { lines, layers, paired }
    }

    pub fn line(&self, model: &TimeChartModel, key: &RowKey) -> Swatch {
        self.lines.get(key).copied().unwrap_or_else(|| model.paint(key).into())
    }

    pub fn dash(&self, key: &RowKey, style: &scene_style::TimeChartStyle) -> Option<(f32, f32)> {
        matches!(self.lines.get(key), Some(Swatch::Legend(_, Pattern::Dashed))).then_some((style.paired_dash, style.paired_gap))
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

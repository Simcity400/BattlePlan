use std::borrow::Cow;

use scene_marks::{Key, Node, Point, Rect, RectStyle, Role, ShapedText, Tween};
use scene_style::TypeRole;
use widget_core::ctx::{Ctx, baseline};
use widget_core::date::format_day;
use widget_core::model::RowKey;
use widget_core::out::Out;
use widget_core::{Fact, Format, Formatted, Shown, Value};

use crate::lanes::facts::Index;
use crate::lanes::layout::{Geo, LaneTarget};
use crate::lanes::model::{LanesModel, Score};
use crate::legend::{self, Entry, Legend, Placed, Sample};
use crate::scale::Ramp;

pub const FRIENDLY: &str = "Friendly";
pub const ENEMY: &str = "Enemy";
pub const PEAK: &str = "Peak";
pub const SHIPS_AT: &str = "Ships At";
pub const OWN: &str = "Own";
pub const SEPARATOR: &str = " · ";
pub(crate) const VERSUS: &str = " : ";

static WHOLE: Format = Format::Integer;

pub fn figure(v: &Value) -> Formatted {
    Fact::new("", Cow::Borrowed(v), &WHOLE).text().clone()
}

pub fn pair(score: &Score) -> String {
    format!("{}{VERSUS}{}", figure(&score.friendly).drawn, figure(&score.enemy).drawn)
}

pub const SHARE: &str = "Share";

pub fn leading(score: &Score) -> Option<(&'static str, String)> {
    let (friendly, enemy) = (score.friendly.measured()?, score.enemy.measured()?);
    if friendly.is_negative() || enemy.is_negative() {
        return None;
    }
    let (side, held) = if friendly >= enemy { (FRIENDLY, friendly) } else { (ENEMY, enemy) };
    let share = widget_core::fixed::Ratio::of(held, friendly.checked_add(enemy).ok()?).ok().flatten()?;
    Some((side, widget_core::format::format_share_ratio(share.numerator(), share.denominator()).ok()?))
}

pub(crate) fn state_and_share(state: &str, score: &Score) -> Option<String> {
    let (side, share) = leading(score)?;
    Some(if state == side { format!("{state}{SEPARATOR}{SHARE} {share}") } else { format!("{state}{SEPARATOR}{side} {share}") })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub friendly: Tween<Rect>,
    pub enemy: Tween<Rect>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Detail {
    pub lane: RowKey,
    pub area: Rect,
    pub keys: Placed,
    pub peak: Option<(Point, ShapedText, String)>,
    pub peak_shown: Shown,
    pub plot: Rect,
    pub mid: f32,
    pub columns: Vec<Column>,
    pub missing: Vec<Rect>,
    pub ships: Option<(Point, ShapedText, Shown, String)>,
    pub spoken: (String, String),
}

struct Bins {
    friendly: Vec<f64>,
    enemy: Vec<f64>,
    missing: Vec<(f32, f32)>,
    peak: Option<Value>,
}

fn measured(v: &Value) -> Option<f64> {
    v.measured().map(|f| f.approx_f64().max(0.0))
}

fn binned(m: &LanesModel, index: &Index, lane: &RowKey, geo: &Geo, plot: Rect, step: f32) -> Bins {
    let n = (plot.width() / step).ceil().max(0.0) as usize;
    let mut bins = Bins { friendly: vec![0.0; n], enemy: vec![0.0; n], missing: Vec::new(), peak: None };
    let playhead = geo.x(m.hour + 1);
    let mut top: Option<(f64, &Value)> = None;
    for s in index.scores(m, lane).filter(|s| s.last(m.hour) >= geo.start) {
        let x0 = geo.x(s.start.max(geo.start));
        let x1 = geo.x(s.last(m.hour) + 1).min(playhead).max(x0);
        if s.friendly.measured().is_none() || s.enemy.measured().is_none() {
            let missing = matches!(s.friendly, Value::NotRecorded(_)) || matches!(s.enemy, Value::NotRecorded(_));
            if missing {
                bins.missing.push((x0, x1));
            }
        }
        for v in [&s.friendly, &s.enemy] {
            if let Some(x) = measured(v)
                && top.is_none_or(|(t, _)| x > t)
            {
                top = Some((x, v));
            }
        }
        if n == 0 {
            continue;
        }
        let first = (((x0 - plot.x0) / step).floor().max(0.0) as usize).min(n - 1);
        let last = ((((x1 - plot.x0) / step).ceil() as usize).saturating_sub(1)).clamp(first, n - 1);
        let (f, e) = (measured(&s.friendly).unwrap_or(0.0), measured(&s.enemy).unwrap_or(0.0));
        for i in first..=last {
            bins.friendly[i] = bins.friendly[i].max(f);
            bins.enemy[i] = bins.enemy[i].max(e);
        }
    }
    bins.peak = top.map(|(_, v)| v.clone());
    bins
}

fn heights(bins: &Bins, half: f32) -> impl Iterator<Item = (f32, f32)> + '_ {
    let peak = bins.peak.as_ref().and_then(measured).filter(|p| *p > 0.0);
    bins.friendly.iter().zip(&bins.enemy).map(move |(f, e)| match peak {
        Some(p) => ((f / p) as f32 * half, (e / p) as f32 * half),
        None => (0.0, 0.0),
    })
}

fn ships_line(m: &LanesModel) -> Option<(String, Shown)> {
    let (own, enemy) = m.spec.0.ships.as_ref()?;
    let (own, enemy) = (figure(own), figure(enemy));
    let shown = Shown::of(own.look).max(Shown::of(enemy.look));
    Some((format!("{SHIPS_AT} {}: {} {OWN}{SEPARATOR}{} {ENEMY}", format_day(m.hour), own.drawn, enemy.drawn), shown))
}

pub fn place(m: &LanesModel, next: Option<&LanesModel>, index: &Index, next_index: Option<&Index>, lane: &RowKey, geo: &Geo, area: Rect, cx: &Ctx<'_>) -> Option<Detail> {
    let st = &cx.styles.heat_lanes;
    let unit = m.spec.0.scores.as_deref()?;
    let legend = Legend {
        entries: vec![Entry::key(&format!("{FRIENDLY} {unit}"), Sample::Shade(Ramp::Diverging, 1.0)), Entry::key(&format!("{ENEMY} {unit}"), Sample::Shade(Ramp::Diverging, 0.0))],
        ..Legend::default()
    };
    let head = Rect::new(area.x0, area.y0, geo.plot.x1, area.y0 + cx.styles.legend.row_height);
    let ships = ships_line(m);
    let ships_h = if ships.is_some() { cx.styles.legend.row_height } else { 0.0 };
    let plot = Rect::new(geo.plot.x0, head.y1 + st.plot_top_pad, geo.plot.x1, area.y1 - ships_h);
    if plot.height() < st.score_min || plot.width() <= 0.0 {
        return None;
    }
    let step = st.score_column + st.score_column_gap;
    let bins = binned(m, index, lane, geo, plot, step);
    let peak = bins.peak.as_ref().map(figure);
    let peak_text = peak.as_ref().map(|p| {
        let said = format!("{PEAK} {}", p.drawn);
        (cx.shape(&said, TypeRole::Label, None), said)
    });
    let keys_w = head.width() - peak_text.as_ref().map_or(0.0, |(t, _)| t.width + st.pad);
    let keys = legend::place(&legend, Rect::new(head.x0, head.y0, head.x0 + keys_w.max(0.0), head.y1), 1, st.legend_step_width, st.legend_ramp_radius, cx);
    let mid = f32::midpoint(plot.y0, plot.y1).round();
    let half = f32::midpoint(plot.height(), 0.0);
    let later = next.zip(next_index).map(|(n, nx)| binned(n, nx, lane, geo, plot, step));
    let now: Vec<(f32, f32)> = heights(&bins, half).collect();
    let then: Vec<(f32, f32)> = later.as_ref().map_or_else(|| now.clone(), |b| heights(b, half).collect());
    let columns = now
        .iter()
        .zip(&then)
        .enumerate()
        .filter(|(_, (a, b))| a.0 > 0.0 || a.1 > 0.0 || b.0 > 0.0 || b.1 > 0.0)
        .map(|(i, ((f0, e0), (f1, e1)))| {
            let x0 = plot.x0 + i as f32 * step;
            let x1 = (x0 + st.score_column).min(plot.x1);
            Column { friendly: Tween::new(Rect::new(x0, mid - f0, x1, mid), Rect::new(x0, mid - f1, x1, mid)), enemy: Tween::new(Rect::new(x0, mid, x1, mid + e0), Rect::new(x0, mid, x1, mid + e1)) }
        })
        .collect();
    let peak_at = peak_text.map(|(t, said)| (Point::new((head.x1 - t.width).round(), baseline(head.y0, head.height(), &t)), t, said));
    let ships = ships.map(|(text, shown)| {
        let t = cx.fit_whole(&text, TypeRole::Label, plot.width());
        (Point::new(plot.x0, baseline(plot.y1, ships_h, &t)), t, shown, text)
    });
    let spoken = (legend.entries.iter().map(|e| e.label.as_str()).collect::<Vec<_>>().join(", "), peak.as_ref().map_or_else(String::new, |p| format!("{PEAK} {}", p.spoken)));
    Some(Detail {
        lane: lane.clone(),
        area: Rect::new(area.x0, area.y0, area.x1, plot.y1 + ships_h),
        keys,
        peak_shown: peak.as_ref().map_or(Shown::Exact, |p| Shown::of(p.look)),
        peak: peak_at,
        plot,
        mid,
        columns,
        missing: bins.missing.iter().map(|(a, b)| Rect::new(*a, plot.y0, b.max(a + cx.hairline()), plot.y1)).collect(),
        ships,
        spoken,
    })
}

pub fn marks(d: &Detail, cx: &Ctx<'_>, out: &mut Out<LaneTarget>) {
    drawing(d, cx, out);
    out.area(LaneTarget::Lane(d.lane.clone()), d.plot);
    out.node(Node::new(Key::of(("heat-lanes", "scores", "node")), Role::Image, d.plot).name(d.spoken.0.clone()).value(d.spoken.1.clone(), d.spoken.1.clone()));
}

pub fn drawing(d: &Detail, cx: &Ctx<'_>, out: &mut Out<LaneTarget>) {
    let st = &cx.styles.heat_lanes;
    let k = |part: &'static str| Key::of(("heat-lanes", "scores", part));
    legend::draw(out, k("keys"), &d.keys.marks, cx);
    let muted = cx.ink(st.muted_ink);
    if let Some((at, t, _)) = &d.peak {
        out.b.text(k("peak"), *at, t, muted);
    }
    out.b.rect(k("mid"), Rect::new(d.plot.x0, d.mid, d.plot.x1, d.mid + cx.hairline()), &RectStyle::fill(cx.ink(st.axis_rule)));
    let (friendly, enemy) = (legend::shade(Ramp::Diverging, 1.0, cx), legend::shade(Ramp::Diverging, 0.0, cx));
    for (i, c) in d.columns.iter().enumerate() {
        out.b.rect(Key::of(("heat-lanes", "score-up", i)), c.friendly, &friendly);
        out.b.rect(Key::of(("heat-lanes", "score-down", i)), c.enemy, &enemy);
    }
    for (i, r) in d.missing.iter().enumerate() {
        legend::missing_hatch(out, Key::of(("heat-lanes", "score-missing", i)), *r, 0.0, cx);
    }
    if let Some((at, t, ..)) = &d.ships {
        out.b.text(k("ships"), *at, t, muted);
    }
}

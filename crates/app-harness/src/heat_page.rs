use std::sync::Arc;

use scene_marks::{ArtId, Fades, Patch, Rect, RampId};
use scene_render::{Layer, Placement};
use scene_style::{FamilyStyles, Mode, RampKind, Scale, Theme, Tokens};
use scene_text::TextSystem;
use widget_core::body::Subject;
use widget_core::model::{Model, Paint, Valid};
use widget_core::paint::ramp_id;
use widget_core::value::{Bound, Reason};
use widget_core::{Art, Body, Clock, Ctx, Fixed, Format, FrameContent, Panel, TimeChip, Value};
use widget_heat::{Category, Entry, Head, HeatLanes, HeatMatrix, LaneHead, LanesBuilder, LanesModel, MatrixBuilder, MatrixModel, Scale as HeatScale, Tile};

use crate::Look;
use crate::family_page::{Flags, JAN_1936, NAMES, TAGS, flags, look, wave};
use crate::page::{PageConfig, StepStats};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeatKind {
    TradeFlows,
    Relations,
    Coverage,
    Spies,
    Air,
    Weather,
    Convoys,
    AirDrill,
    NavalDrill,
}

pub const HEAT: [HeatKind; 9] = [HeatKind::TradeFlows, HeatKind::Relations, HeatKind::Coverage, HeatKind::Spies, HeatKind::Air, HeatKind::Weather, HeatKind::Convoys, HeatKind::AirDrill, HeatKind::NavalDrill];

fn known(v: i64) -> Value {
    Value::known(Fixed::integer(i128::from(v)))
}

fn reason(r: &str) -> Reason {
    Reason::new(r).expect("reason")
}

fn head(e: usize) -> Head {
    Head::named(NAMES[e]).art(Art::new(format!("flag:{e}"), TAGS[e])).short(TAGS[e])
}

pub struct TradeReply {
    pub hour: i32,
    pub countries: Vec<usize>,
    pub links: Vec<(usize, usize, Option<i64>)>,
}

pub fn trade_flows(reply: &TradeReply) -> Valid<MatrixModel> {
    let mut b = MatrixBuilder::new(reply.hour, HeatScale::sequential(Format::Integer).unit("per day"));
    b.wide().corner("Exporter ↓ · importer →");
    for &e in &reply.countries {
        b.column(TAGS[e], head(e));
    }
    for &e in &reply.countries {
        let mut r = b.row(TAGS[e], head(e)).absent(Entry::word("No trade")).cell(TAGS[e], Entry::word("Itself"));
        for (from, to, v) in reply.links.iter().filter(|l| l.0 == e) {
            let v = v.map_or_else(|| Value::NotRecorded(reason("This trade link was not recorded.")), known);
            if from != to {
                r = r.cell(TAGS[*to], Entry::value(v));
            }
        }
    }
    b.build().expect("trade flows build")
}

pub struct RelationsReply {
    pub hour: i32,
    pub countries: Vec<(usize, &'static str, &'static str)>,
    pub opinions: Vec<(usize, usize, Option<i64>)>,
}

pub fn diplomatic_relations(reply: &RelationsReply) -> Valid<MatrixModel> {
    let mut b = MatrixBuilder::new(reply.hour, HeatScale::diverging(Format::Integer).fixed(Fixed::integer(-200), Fixed::integer(200)));
    b.corner("Opinion of ↓ · toward →");
    for &(e, g, l) in &reply.countries {
        b.column(TAGS[e], head(e).group(g, l));
    }
    for &(e, g, l) in &reply.countries {
        let mut r = b.row(TAGS[e], head(e).group(g, l)).absent(Entry::value(Value::Zero)).cell(TAGS[e], Entry::word("Itself"));
        for (_, to, v) in reply.opinions.iter().filter(|o| o.0 == e && o.1 != e) {
            r = r.cell(TAGS[*to], Entry::value(v.map_or_else(|| Value::NotRecorded(reason("Opinions are not recorded for this pair.")), known)));
        }
    }
    b.build().expect("relations build")
}

pub struct CoverageReply {
    pub hour: i32,
    pub owners: Vec<usize>,
    pub targets: Vec<usize>,
    pub networks: Vec<(usize, usize, i64, bool)>,
    pub unlisted: Option<&'static str>,
}

pub fn intel_coverage(reply: &CoverageReply) -> Valid<MatrixModel> {
    let mut b = MatrixBuilder::new(reply.hour, HeatScale::sequential(Format::Share).fixed(Fixed::ZERO, Fixed::integer(1)));
    for &e in &reply.targets {
        b.column(TAGS[e], head(e));
    }
    for &e in &reply.owners {
        let absent = match reply.unlisted {
            Some(why) if e % 3 == 0 => Entry::value(Value::NotRecorded(reason(why))),
            _ => Entry::word("No network"),
        };
        let mut r = b.row(TAGS[e], head(e)).absent(absent);
        for &(_, t, pct, partial) in reply.networks.iter().filter(|n| n.0 == e) {
            let share = Fixed::new(i128::from(pct), 2).expect("a share");
            let v = if partial { Value::partial(share, reason("Some provinces were not read."), Bound::AtLeast) } else { Value::known(share) };
            r = r.cell(TAGS[t], Entry::value(v));
        }
    }
    b.build().expect("coverage build")
}

pub struct SpiesReply {
    pub hour: i32,
    pub countries: Vec<usize>,
    pub operatives: Vec<(usize, usize, i64)>,
    pub capacity: Vec<(usize, Option<(i64, i64)>)>,
    pub unknown_owner: Option<usize>,
}

pub fn who_spies(reply: &SpiesReply) -> Valid<MatrixModel> {
    let mut b = MatrixBuilder::new(reply.hour, HeatScale::sequential(Format::Integer));
    b.wide().corner("Spy ↓ · target →").margin("Active / maximum", Format::Integer).own("Own country: counter-intelligence");
    for &e in &reply.countries {
        b.column(TAGS[e], head(e));
    }
    for &e in &reply.countries {
        let unread = reply.unknown_owner == Some(e);
        let absent = if unread { Entry::value(Value::NotRecorded(reason("This agency's operatives were not recorded."))) } else { Entry::word("No operatives") };
        let mut r = b.row(TAGS[e], head(e)).absent(absent);
        for &(_, t, n) in reply.operatives.iter().filter(|o| o.0 == e) {
            let v = if e == 1 && t == 3 { Value::partial(Fixed::integer(i128::from(n)), reason("Two operatives' targets were not recorded."), Bound::AtLeast) } else { known(n) };
            r = r.cell(TAGS[t], Entry::value(v));
        }
        match reply.capacity.iter().find(|c| c.0 == e).and_then(|c| c.1) {
            Some((active, max)) => {
                r.margin(known(active)).cap(known(max));
            }
            None => {
                r.margin(Value::NotRecorded(reason("The agency was not recorded.")));
            }
        }
    }
    b.build().expect("spies build")
}

pub struct LaneSeries {
    pub key: &'static str,
    pub name: &'static str,
    pub days: Vec<Option<Tile>>,
}

pub struct LanesReply {
    pub hour: i32,
    pub first: i32,
    pub last: i32,
    pub lanes: Vec<LaneSeries>,
    pub gaps: Vec<(i32, i32)>,
}

pub fn lanes_of(reply: &LanesReply, scale: HeatScale, categories: &[Category]) -> Valid<LanesModel> {
    let mut b = LanesBuilder::new(reply.hour, (reply.first, reply.last), scale);
    for c in categories {
        b.category(c.clone());
    }
    for &(a, z) in &reply.gaps {
        b.gap(a, z, reason("The recording holds no hour here."));
    }
    for l in &reply.lanes {
        b.lane(l.key, LaneHead::named(l.name));
    }
    let mut runs: Vec<(i32, &str, Option<i32>, Tile)> = Vec::new();
    for l in &reply.lanes {
        let mut open: Option<(i32, Tile)> = None;
        for (d, tile) in l.days.iter().enumerate() {
            let start = reply.first + d as i32 * 24;
            if start > reply.hour {
                break;
            }
            match (&open, tile) {
                (Some((_, t)), Some(now)) if t == now => {}
                (_, now) => {
                    if let Some((s, t)) = open.take() {
                        runs.push((s, l.key, Some(start - 1), t));
                    }
                    open = now.clone().map(|t| (start, t));
                }
            }
        }
        if let Some((s, t)) = open {
            runs.push((s, l.key, None, t));
        }
    }
    runs.sort_by_key(|r| r.0);
    for (s, k, e, t) in runs {
        b.run(k, s, e, t);
    }
    b.build().expect("lanes build")
}

fn drill_into(name: &str, title: &str) -> widget_core::drill::Into {
    widget_core::drill::Into { ids: vec![Arc::from("ch")], name: Arc::from(name), title: Arc::from(format!("{name} {title}")) }
}

fn drilled_region(hour: i32, naval: bool) -> Valid<LanesModel> {
    let first = JAN_1936;
    let scale = if naval { HeatScale::sequential(Format::Integer) } else { HeatScale::diverging(Format::RecordedPercent).fixed(Fixed::ZERO, Fixed::integer(100)).around(Fixed::integer(50)).unit("%") };
    let mut b = LanesBuilder::new(hour, (first, first + 24 * 120 - 1), scale);
    if naval {
        b.category(Category::on_ramp("friendly", "Friendly Control", widget_heat::Ramp::Diverging, Fixed::integer(1)).shortened("Friendly"))
            .category(Category::on_ramp("contested", "Contested Control", widget_heat::Ramp::Diverging, Fixed::new(5, 1).expect("half")).shortened("Contested"))
            .category(Category::on_ramp("enemy", "Enemy Control", widget_heat::Ramp::Diverging, Fixed::ZERO).shortened("Enemy"))
            .scored("Dominance")
            .ships(known(0), known(452));
    } else {
        b.ends("Enemy", "Friendly").scored("Air Score");
    }
    let (name, title) = if naval { ("English Channel", "Naval Supremacy") } else { ("Belarus", "Air Superiority") };
    b.lane("ch", LaneHead::named(if naval { "Control" } else { "Friendly Share" }));
    b.drill(widget_core::Drillable { trail: vec![drill_into(name, title)], ..widget_core::Drillable::default() });
    let days = day_of(first, hour);
    let mut open: Option<(i32, Tile)> = None;
    let mut runs = Vec::new();
    for d in 0..=days {
        let start = first + d as i32 * 24;
        let (friendly, enemy) = if d < 20 { (0, 0) } else { (wave(1, start, 3_000.0).max(0), wave(5, start, 1_200.0).max(0)) };
        let tile = (friendly + enemy > 0).then(|| match naval {
            true if friendly > enemy * 2 => Tile::Category(Arc::from("friendly")),
            true if enemy > friendly * 2 => Tile::Category(Arc::from("enemy")),
            true => Tile::Category(Arc::from("contested")),
            false => Tile::Level(Value::known(Fixed::new(i128::from(friendly * 10_000 / (friendly + enemy)), 2).expect("share"))),
        });
        if open.as_ref().map(|(_, t)| Some(t)) != Some(tile.as_ref()) {
            if let Some((s, t)) = open.take() {
                runs.push((s, Some(start - 1), t));
            }
            open = tile.map(|t| (start, t));
        }
        if friendly + enemy > 0 {
            b.score("ch", start, if d == days { None } else { Some(start + 23) }, known(friendly), known(enemy));
        }
    }
    if let Some((s, t)) = open {
        runs.push((s, None, t));
    }
    for (s, e, t) in runs {
        b.run("ch", s, e, t);
    }
    b.build().expect("a drilled region builds")
}

fn day_of(reply_first: i32, hour: i32) -> usize {
    usize::try_from((hour - reply_first) / 24).unwrap_or(0)
}

pub fn air(hour: i32) -> Valid<LanesModel> {
    let first = JAN_1936;
    let lanes = ["English Channel", "Lowlands", "Rhine Valley", "Northern Sea"]
        .iter()
        .enumerate()
        .map(|(i, name)| LaneSeries {
            key: ["ch", "lo", "rh", "ns"][i],
            name,
            days: (0..=day_of(first, hour))
                .map(|d| {
                    let w = wave(i + 4, first + d as i32 * 24 * 5, 60.0) - 60;
                    let v = (w / 10 * 10).clamp(-100, 100);
                    Some(if i == 3 && d % 9 == 4 { Tile::Level(Value::NotRecorded(reason("A side's air score was not recorded."))) } else { Tile::Level(known(v)) })
                })
                .collect(),
        })
        .collect();
    let reply = LanesReply { hour, first, last: first + 24 * 120 - 1, lanes, gaps: Vec::new() };
    lanes_of(&reply, HeatScale::diverging(Format::Integer).fixed(Fixed::integer(-100), Fixed::integer(100)), &[])
}

pub fn weather(hour: i32) -> Valid<LanesModel> {
    let first = JAN_1936;
    let cats = [
        Category::new("clear", "Clear", None),
        Category::new("rain", "Rain", Some(Paint::Series(2))),
        Category::new("snow", "Snow", Some(Paint::Series(6))),
        Category::new("mud", "Mud", Some(Paint::Series(11))),
    ];
    let lanes = ["Ardennes", "Bavaria", "Picardy", "Silesia", "Flanders"]
        .iter()
        .enumerate()
        .map(|(i, name)| LaneSeries {
            key: ["ar", "ba", "pi", "si", "fl"][i],
            name,
            days: (0..=day_of(first, hour))
                .map(|d| {
                    let w = wave(i, first + d as i32 * 24 * 3, 10.0);
                    if i == 4 && d % 11 == 7 {
                        return Some(Tile::Parts(Arc::from([(Arc::from("rain"), Value::known(Fixed::new(6, 1).expect("share"))), (Arc::from("mud"), Value::known(Fixed::new(2, 1).expect("share")))])));
                    }
                    Some(Tile::Category(cats[usize::try_from(w).unwrap_or(0) % cats.len()].key.clone()))
                })
                .collect(),
        })
        .collect();
    let reply = LanesReply { hour, first, last: first + 24 * 90 - 1, lanes, gaps: Vec::new() };
    lanes_of(&reply, HeatScale::sequential(Format::Integer), &cats)
}

pub fn convoys(hour: i32) -> Valid<LanesModel> {
    let first = JAN_1936;
    let gap = (first + 24 * 30, first + 24 * 38 - 1);
    let lanes = ["North Atlantic", "Bay of Biscay", "Western Approaches", "Norwegian Sea"]
        .iter()
        .enumerate()
        .map(|(i, name)| LaneSeries {
            key: ["na", "bb", "wa", "nw"][i],
            name,
            days: (0..=day_of(first, hour))
                .map(|d| {
                    let at = first + d as i32 * 24;
                    if at >= gap.0 && at <= gap.1 || i == 3 && d < 12 {
                        return None;
                    }
                    let v = (40 + wave(i + 9, first + d as i32 * 24 * 4, 30.0) % 60).min(100) / 5 * 5;
                    Some(if i == 1 && d % 7 == 3 { Tile::Level(Value::partial(Fixed::integer(i128::from(v)), reason("One route was not read."), Bound::Partial)) } else { Tile::Level(known(v)) })
                })
                .collect(),
        })
        .collect();
    let reply = LanesReply { hour, first, last: first + 24 * 90 - 1, lanes, gaps: vec![gap] };
    lanes_of(&reply, HeatScale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100)).unit("%"), &[])
}

pub fn matrix(kind: HeatKind, hour: i32) -> Option<Valid<MatrixModel>> {
    let ten: Vec<usize> = (0..10).collect();
    let pairs = |n: usize, base: f64, skip: usize| -> Vec<(usize, usize, i64)> { (0..n).flat_map(|a| (0..n).filter(move |b| (a * 7 + b * 3) % skip != 0).map(move |b| (a, b, wave(a * n + b, hour, base)))).collect() };
    Some(match kind {
        HeatKind::TradeFlows => trade_flows(&TradeReply {
            hour,
            countries: ten,
            links: pairs(10, 40.0, 3).into_iter().map(|(a, b, v)| (a, b, ((a + b) % 13 != 5).then_some(v))).collect(),
        }),
        HeatKind::Relations => {
            let sides = [("f1", "Concord"), ("f2", "League"), ("f3", "Unaligned")];
            let countries = (0..8).map(|e| (e, sides[e % 3].0, sides[e % 3].1)).collect::<Vec<_>>();
            let mut countries = countries;
            countries.sort_by_key(|c| c.1);
            let opinions = pairs(8, 120.0, 4).into_iter().map(|(a, b, v)| (a, b, ((a + b) % 11 != 3).then_some((v - 130).clamp(-200, 200)))).collect();
            diplomatic_relations(&RelationsReply { hour, countries, opinions })
        }
        HeatKind::Coverage => intel_coverage(&CoverageReply {
            hour,
            owners: (0..7).collect(),
            targets: (0..9).collect(),
            networks: pairs(7, 50.0, 3).into_iter().filter(|p| p.1 < 9).map(|(a, b, v)| (a, b, (v % 100).clamp(0, 100), (a + b) % 5 == 1)).collect(),
            unlisted: Some("Networks of this agency were not listed."),
        }),
        HeatKind::Spies => who_spies(&SpiesReply {
            hour,
            countries: (0..7).collect(),
            operatives: pairs(7, 3.0, 4).into_iter().filter(|p| (p.0 + p.1) % 2 == 0).collect(),
            capacity: (0..7).map(|e| (e, (e != 4).then(|| (wave(e, hour, 3.0).min(8), 8)))).collect(),
            unknown_owner: Some(5),
        }),
        _ => return None,
    })
}

pub fn lanes(kind: HeatKind, hour: i32) -> Option<Valid<LanesModel>> {
    Some(match kind {
        HeatKind::Air => air(hour),
        HeatKind::Weather => weather(hour),
        HeatKind::Convoys => convoys(hour),
        HeatKind::AirDrill => drilled_region(hour, false),
        HeatKind::NavalDrill => drilled_region(hour, true),
        _ => return None,
    })
}

pub fn frame(kind: HeatKind, playing: bool) -> FrameContent {
    let (title, summary, icon) = match kind {
        HeatKind::TradeFlows => ("Trade flows", "Per day", widget_core::Icon::Flows),
        HeatKind::Relations => ("Diplomatic relations", "Opinion", widget_core::Icon::Handshake),
        HeatKind::Coverage => ("Intel network coverage", "Share covered", widget_core::Icon::Eye),
        HeatKind::Spies => ("Who spies on whom", "Operatives", widget_core::Icon::Target),
        HeatKind::Air => ("Air superiority timeline", "By region", widget_core::Icon::Plane),
        HeatKind::Weather => ("Weather by region", "Conditions", widget_core::Icon::Cloud),
        HeatKind::Convoys => ("Convoy health", "Efficiency", widget_core::Icon::Anchor),
        HeatKind::AirDrill => ("Air Superiority", "Timeline", widget_core::Icon::Plane),
        HeatKind::NavalDrill => ("Naval Supremacy", "Timeline", widget_core::Icon::Anchor),
    };
    FrameContent {
        title: title.into(),
        icon: Some(icon.art()),
        summary: Some(summary.into()),
        country: None,
        views: None,
        time: Some(TimeChip::Live { playing }),
        editing: false,
        measure: None,
        busy: false,
        window: None,
        back: None,
        exported: None,
    }
}

fn subject() -> Subject {
    Subject { subject: "this heat map".into(), things: "cells".into(), loading_label: None, pinned: true }
}

pub enum HeatPanel {
    Matrix(Box<Panel<HeatMatrix>>, Option<Box<Valid<MatrixModel>>>),
    Lanes(Box<Panel<HeatLanes>>, Option<Box<Valid<LanesModel>>>),
}

pub struct HeatLive {
    pub kind: HeatKind,
    pub panel: HeatPanel,
    reading: i32,
}

impl HeatLive {
    pub fn new(kind: HeatKind, size: (f32, f32)) -> Self {
        let panel = if matrix(kind, JAN_1936).is_some() {
            HeatPanel::Matrix(Box::new(Panel::new(frame(kind, true), subject(), size)), None)
        } else {
            let mut panel = Box::new(Panel::new(frame(kind, true), subject(), size));
            if let Some(into) = lanes(kind, JAN_1936).and_then(|m| m.spec.0.drill.clone()).and_then(|d| d.trail.into_iter().next()) {
                panel.set_drilling(widget_core::Drilling { steps: vec![into], ..widget_core::Drilling::default() });
            }
            HeatPanel::Lanes(panel, None)
        };
        Self { kind, panel, reading: i32::MIN }
    }

    pub fn step(&mut self, cx: &Ctx<'_>, hour: f64, clock: &Clock, fades: Fades, playing: bool) -> (Patch, bool) {
        let k = hour.floor() as i32;
        let fresh = k != self.reading;
        self.reading = k;
        let ahead = clock.interval.is_finite() && clock.interval * 60.0 >= 1.0;
        match &mut self.panel {
            HeatPanel::Matrix(p, held) => {
                if fresh {
                    let next = matrix(self.kind, k).expect("a view");
                    let now = match held.take() {
                        Some(mut h) => {
                            let d = h.diff(&next);
                            h.apply(&d).expect("a diff applies to the model it was taken from");
                            *h
                        }
                        None => next,
                    };
                    p.set_body(Body::Picture);
                    p.set_model(now, ahead.then(|| matrix(self.kind, k + 1)).flatten());
                    p.set_frame(frame(self.kind, playing));
                }
                let rebuilt = p.rebuild(cx, fades);
                if let Some(r) = p.recycle() {
                    *held = Some(Box::new(r));
                }
                p.pose(cx, clock);
                (p.patch(), rebuilt)
            }
            HeatPanel::Lanes(p, held) => {
                if fresh {
                    let next = lanes(self.kind, k).expect("a view");
                    let now = match held.take() {
                        Some(mut h) => {
                            let d = h.diff(&next);
                            h.apply(&d).expect("a diff applies to the model it was taken from");
                            *h
                        }
                        None => next,
                    };
                    p.set_body(Body::Picture);
                    p.set_model(now, ahead.then(|| lanes(self.kind, k + 1)).flatten());
                    p.set_frame(frame(self.kind, playing));
                }
                let rebuilt = p.rebuild(cx, fades);
                if let Some(r) = p.recycle() {
                    *held = Some(Box::new(r));
                }
                p.pose(cx, clock);
                (p.patch(), rebuilt)
            }
        }
    }

    pub fn scene(&self) -> &scene_marks::Scene {
        match &self.panel {
            HeatPanel::Matrix(p, _) => p.scene(),
            HeatPanel::Lanes(p, _) => p.scene(),
        }
    }
}

pub fn ramps(tokens: &Tokens) -> [(RampId, &scene_style::Ramp); 2] {
    [RampKind::Sequential, RampKind::Diverging].map(|k| (ramp_id(k), tokens.ramp(k)))
}

pub fn single(kind: HeatKind, hour: i32, size: (f32, f32), mode: Mode, scale: f32, text: &TextSystem) -> Patch {
    let s = Scale::new(scale).expect("scale");
    let tokens = Tokens::resolve(Theme::built_in(mode), s);
    let styles = FamilyStyles::at(s);
    let cx = Ctx::new(&tokens, &styles, text, crate::ctx_revision(mode, scale)).with_art(&Flags);
    let mut live = HeatLive::new(kind, size);
    live.step(&cx, f64::from(hour), &Clock::still(0.0), Fades::NONE, false).0
}

pub struct HeatPage {
    pub cfg: PageConfig,
    pub tokens: Tokens,
    pub styles: FamilyStyles,
    pub widgets: Vec<(Placement, HeatLive)>,
    pub hour: f64,
}

impl HeatPage {
    pub fn new(cfg: PageConfig) -> Self {
        let scale = Scale::new(cfg.scale).expect("positive scale");
        let tokens = Tokens::resolve(Theme::built_in(cfg.mode), scale);
        let styles = FamilyStyles::at(scale);
        let cols = 3usize;
        let rows = HEAT.len().div_ceil(cols);
        let (pw, ph) = (cfg.size.0 as f32, cfg.size.1 as f32);
        let gap = (styles.frame.body_pad_x * cfg.scale).round();
        let cw = ((pw - gap * (cols as f32 + 1.0)) / cols as f32).floor();
        let rh = ((ph - gap * (rows as f32 + 1.0)) / rows as f32).floor();
        let widgets = HEAT
            .iter()
            .enumerate()
            .map(|(i, &kind)| {
                let (c, r) = ((i % cols) as f32, (i / cols) as f32);
                let x = (gap + c * (cw + gap)).round();
                let y = (gap + r * (rh + gap)).round();
                (Placement { rect: Rect::new(x, y, x + cw, y + rh), layer: Layer::Page }, HeatLive::new(kind, (cw, rh)))
            })
            .collect();
        HeatPage { cfg, tokens, styles, widgets, hour: f64::from(JAN_1936 + 24 * 40) }
    }
}

impl crate::Page for HeatPage {
    fn look(&self) -> Look {
        look(&self.tokens)
    }

    fn ramps(&self) -> Vec<(RampId, &scene_style::Ramp)> {
        ramps(&self.tokens).to_vec()
    }

    fn flags(&self) -> Vec<(ArtId, u32, u32, Vec<u8>)> {
        flags(&self.styles, &self.tokens)
    }

    fn placements(&self) -> Vec<Placement> {
        self.widgets.iter().map(|(p, _)| *p).collect()
    }

    fn step(&mut self, dt: f64, text: &TextSystem, out: &mut dyn FnMut(usize, &Placement, Patch)) -> StepStats {
        self.hour += dt * self.cfg.hours_per_second;
        let cx = Ctx::new(&self.tokens, &self.styles, text, crate::ctx_revision(self.cfg.mode, self.cfg.scale)).with_art(&Flags);
        let interval = (1.0 / self.cfg.hours_per_second) as f32;
        let clock = Clock { dt: dt as f32, fraction: self.hour.fract() as f32, interval, playing: true, reduced: false, reset: false };
        let fades = crate::family_page::fades(&self.tokens, interval);
        let mut stats = StepStats::default();
        for (i, (placement, live)) in self.widgets.iter_mut().enumerate() {
            let t = std::time::Instant::now();
            let (p, rebuilt) = live.step(&cx, self.hour, &clock, fades, true);
            stats.panel_seconds += t.elapsed().as_secs_f64();
            stats.rebuilt += usize::from(rebuilt);
            stats.marks += live.scene().mark_count();
            stats.records += live.scene().record_count();
            out(i, placement, p);
        }
        stats
    }
}

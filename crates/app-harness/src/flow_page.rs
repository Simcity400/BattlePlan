use scene_marks::{Fades, Patch};
use scene_style::{Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use widget_core::body::Subject;
use widget_core::model::{Paint, Refusal, Valid};
use widget_core::legend_at::LegendAt;
use widget_core::value::Reason;
use widget_core::{Art, Body, Clock, CountryChip, Ctx, Fixed, Format, FrameContent, NumberFormat, Panel, Target, Text, TextValue, TimeChip, Value, ViewSwitch};
use widget_flow::{End, Flow, FlowBuilder, FlowModel, FlowTarget, Side, Tint, Who};

use crate::family_page::{Flags, JAN_1936, NAMES, TAGS, wave};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Licences,
    TradeMany,
    TradeMissing,
    Volunteers,
    HoverRibbon,
    HoverNode,
    Drilled,
    Hidden,
    Compressed,
}

pub const SHAPES: [Shape; 9] = [Shape::Licences, Shape::TradeMany, Shape::TradeMissing, Shape::Volunteers, Shape::HoverRibbon, Shape::HoverNode, Shape::Drilled, Shape::Hidden, Shape::Compressed];

impl Shape {
    pub fn name(self) -> &'static str {
        match self {
            Shape::Licences => "handful",
            Shape::TradeMany => "others",
            Shape::TradeMissing => "missing_edge",
            Shape::Volunteers => "bipartite",
            Shape::HoverRibbon => "hover_ribbon",
            Shape::HoverNode => "hover_node",
            Shape::Drilled => "drilled",
            Shape::Hidden => "legend_hidden",
            Shape::Compressed => "compressed",
        }
    }

    pub fn size(self) -> (f32, f32) {
        match self {
            Shape::Compressed => (300.0, 320.0),
            _ => (640.0, 320.0),
        }
    }
}

fn known(v: i64) -> Value {
    Value::known(Fixed::integer(i128::from(v)))
}

fn reason(r: &str) -> Reason {
    Reason::new(r).expect("reason")
}

fn text(s: &str) -> TextValue {
    TextValue::Known(Text::new(s).expect("text"))
}

fn country(e: usize) -> Who {
    let who = Who::named(NAMES[e]).paint(Paint::Series(e as u8));
    if e % 5 == 4 { who } else { who.art(Art::new(format!("flag:{e}"), TAGS[e])) }
}

pub struct LicenceReply {
    pub hour: i32,
    pub pairs: Vec<(usize, usize, Vec<i64>)>,
    pub unlinked: Vec<(usize, i64)>,
}

const DESIGNS: [&str; 3] = ["Medium Tank Mk 2", "Fighter Model 1940", "Infantry Rifle Kit"];

pub fn licences(reply: &LicenceReply) -> Result<Valid<FlowModel>, Refusal> {
    let mut b = FlowBuilder::bipartite(reply.hour, "Licensed Production", Format::Integer);
    b.headers("Licensed From", "Licensed To").unit("IC Per Day").verbs("Licensed Out", "Licensed In").tint(Tint::Sender).top(10).none("No production licences at this date.");
    for (n, name) in DESIGNS.iter().enumerate() {
        b.part(&format!("design:{n}"), text(name), None);
    }
    let mut froms: Vec<usize> = reply.pairs.iter().map(|p| p.0).collect();
    let mut tos: Vec<usize> = reply.pairs.iter().map(|p| p.1).collect();
    froms.sort_unstable();
    froms.dedup();
    tos.sort_unstable();
    tos.dedup();
    for e in froms {
        b.node(&format!("l:{e}"), Side::Left, country(e)).country(text(TAGS[e]));
    }
    for e in tos {
        let mut node = b.node(&format!("r:{e}"), Side::Right, country(e)).country(text(TAGS[e]));
        if e == 3 {
            node = node.held();
        }
        if let Some((_, extra)) = reply.unlinked.iter().find(|u| u.0 == e) {
            let flowed: i64 = reply.pairs.iter().filter(|p| p.1 == e).map(|p| p.2.iter().sum::<i64>()).sum();
            node.total(known(flowed + extra)).unaccounted("Licensed Lines Matching No Licence");
        }
    }
    for (from, to, designs) in &reply.pairs {
        let mut edge = b.edge(&format!("l:{from}"), &format!("r:{to}"), known(designs.iter().sum()));
        for (n, v) in designs.iter().enumerate() {
            edge = edge.part(&format!("design:{n}"), if *v == 0 { Value::Zero } else { known(*v) });
        }
    }
    b.build()
}

pub struct TradeReply {
    pub hour: i32,
    pub resources: Vec<(&'static str, &'static str, u8)>,
    pub pairs: Vec<(usize, usize, Vec<Option<i64>>)>,
    pub hidden: Vec<&'static str>,
    pub drilled: Option<usize>,
    pub held: usize,
}

pub fn trade(reply: &TradeReply) -> Result<Valid<FlowModel>, Refusal> {
    let format = Format::Number(NumberFormat::new(0));
    let unread = reason("A deal's daily delivery was not recorded at this hour");
    let mut b = match reply.drilled {
        Some(_) => FlowBuilder::centred(reply.hour, "Delivered", format.clone()),
        None => FlowBuilder::bipartite(reply.hour, "Delivered", format.clone()),
    };
    match reply.drilled {
        Some(_) => b.headers("Suppliers", "Customers").verbs("Supplied", "Bought"),
        None => b.headers("Exporters", "Importers").verbs("Exported", "Imported").top(10),
    };
    b.unit("Units Per Day").others("Other", "Others").none("No trade at this date.").legend(LegendAt::Top, true).hidden(reply.hidden.iter().map(|h| std::sync::Arc::from(*h)).collect());
    for (key, name, ordinal) in &reply.resources {
        b.part(key, text(name), Some(Paint::Series(*ordinal)));
    }
    let shown: Vec<bool> = reply.resources.iter().map(|(k, _, _)| !reply.hidden.contains(k)).collect();
    let pairs: Vec<&(usize, usize, Vec<Option<i64>>)> = reply.pairs.iter().filter(|p| reply.drilled.is_none_or(|c| p.0 == c || p.1 == c)).collect();
    let key = |side: Side, e: usize| match (side, reply.drilled) {
        (_, Some(c)) if e == c => format!("c:{e}"),
        (Side::Left, _) => format!("l:{e}"),
        _ => format!("r:{e}"),
    };
    let mut seen = std::collections::BTreeSet::new();
    let mut drill = widget_core::drill::Drillable::default();
    for p in &pairs {
        for (side, e) in [(Side::Left, p.0), (Side::Right, p.1)] {
            let side = if reply.drilled == Some(e) { Side::Centre } else { side };
            let k = key(side, e);
            if seen.insert(k.clone()) {
                let mut n = b.node(&k, side, country(e)).country(text(TAGS[e]));
                if e == reply.held {
                    n = n.held();
                }
                let _ = n;
                let into = widget_core::drill::Into { ids: vec![TAGS[e].into()], name: NAMES[e].into(), title: format!("{} Trade", NAMES[e]).into(), view: None };
                if side == Side::Centre {
                    drill.trail.push(into);
                } else if reply.drilled.is_none() {
                    drill.parts.push((k.into(), into));
                }
            }
        }
    }
    let (mut into, mut out) = (0, 0);
    for (from, to, amounts) in &pairs {
        let visible: Vec<Option<i64>> = amounts.iter().zip(&shown).map(|(a, s)| if *s { *a } else { Some(0) }).collect();
        let sum: Option<i64> = visible.iter().copied().sum();
        let amount = sum.map_or_else(|| Value::NotRecorded(unread.clone()), known);
        if reply.drilled == Some(*to) {
            into += sum.unwrap_or(0);
        }
        if reply.drilled == Some(*from) {
            out += sum.unwrap_or(0);
        }
        let (fk, tk) = (key(Side::Left, *from), key(Side::Right, *to));
        let mut edge = b.edge(&fk, &tk, amount);
        for ((k, _, _), a) in reply.resources.iter().zip(&visible) {
            edge = edge.part(k, a.map_or_else(|| Value::NotRecorded(unread.clone()), |v| if v == 0 { Value::Zero } else { known(v) }));
        }
    }
    b.drill(drill);
    if reply.drilled.is_some() {
        b.foot(known(into), known(out), format);
    }
    b.build()
}

pub struct VolunteerReply {
    pub hour: i32,
    pub links: Vec<(usize, usize, Option<i64>, Option<i64>)>,
}

pub fn volunteers(reply: &VolunteerReply) -> Result<Valid<FlowModel>, Refusal> {
    let mut b = FlowBuilder::bipartite(reply.hour, "Divisions", Format::Integer);
    b.headers("Senders", "Hosts").unit("Divisions").verbs("Sent", "Hosted").top(10).legend(LegendAt::Top, true).none("No volunteers or expeditionary forces at this date.");
    b.part("volunteers", text("Volunteers"), Some(Paint::Series(0)));
    b.part("expeditionaries", text("Expeditionary Forces"), Some(Paint::Series(1)));
    let mut senders: Vec<usize> = reply.links.iter().map(|l| l.0).collect();
    let mut hosts: Vec<usize> = reply.links.iter().map(|l| l.1).collect();
    senders.sort_unstable();
    senders.dedup();
    hosts.sort_unstable();
    hosts.dedup();
    for e in senders {
        b.node(&format!("s:{e}"), Side::Left, country(e));
    }
    for e in hosts {
        b.node(&format!("h:{e}"), Side::Right, country(e));
    }
    let unread = || Value::NotRecorded(reason("This expeditionary force was not read at this hour."));
    for &(s, h, v, x) in &reply.links {
        let amount = match (v, x) {
            (Some(v), Some(x)) => known(v + x),
            _ => unread(),
        };
        b.edge(&format!("s:{s}"), &format!("h:{h}"), amount).part("volunteers", v.map_or_else(unread, known)).part("expeditionaries", x.map_or_else(unread, known));
    }
    b.build()
}

fn licence_reply(hour: i32) -> LicenceReply {
    LicenceReply {
        hour,
        pairs: vec![(1, 3, vec![wave(1, hour, 30.0), 0, wave(2, hour, 6.0)]), (1, 4, vec![0, wave(3, hour, 12.0), 0]), (2, 3, vec![wave(4, hour, 9.0), 0, 0]), (6, 7, vec![0, 0, wave(5, hour, 4.0)]), (2, 9, vec![wave(6, hour, 3.0), 0, 0])],
        unlinked: vec![(3, 5)],
    }
}

fn resources() -> Vec<(&'static str, &'static str, u8)> {
    vec![("oil", "Oil", 0), ("steel", "Steel", 1), ("rubber", "Rubber", 2)]
}

fn trade_reply(hour: i32, exporters: usize, missing: bool) -> TradeReply {
    let amounts = |e: usize, k: usize| -> Vec<Option<i64>> {
        (0..3).map(|r| if missing && e == 2 && r == 1 { None } else { Some(wave(e * 3 + r, hour, (240 / (k + 1)) as f64 * [1.0, 0.6, 0.3][r])) }).collect()
    };
    let mut pairs = Vec::new();
    for e in 1..=exporters {
        let from = e % NAMES.len();
        for to in [0, 10, 11 + e % 6] {
            if to != from {
                pairs.push((from, to, amounts(from, e + to % 3)));
            }
        }
    }
    TradeReply { hour, resources: resources(), pairs, hidden: Vec::new(), drilled: None, held: 3 }
}

fn volunteer_reply(hour: i32) -> VolunteerReply {
    VolunteerReply { hour, links: vec![(1, 5, Some(wave(1, hour, 6.0)), Some(2)), (2, 5, Some(wave(2, hour, 3.0)), Some(0)), (2, 6, Some(wave(3, hour, 4.0)), Some(1)), (3, 7, None, Some(1)), (8, 6, Some(2), Some(0))] }
}

pub fn model(shape: Shape, hour: i32) -> Valid<FlowModel> {
    let built = match shape {
        Shape::Licences => licences(&licence_reply(hour)),
        Shape::TradeMany | Shape::Compressed => trade(&trade_reply(hour, 18, false)),
        Shape::TradeMissing | Shape::HoverRibbon | Shape::HoverNode => trade(&trade_reply(hour, 4, true)),
        Shape::Volunteers => volunteers(&volunteer_reply(hour)),
        Shape::Drilled => trade(&TradeReply { drilled: Some(0), ..trade_reply(hour, 8, false) }),
        Shape::Hidden => trade(&TradeReply { hidden: vec!["steel"], ..trade_reply(hour, 6, false) }),
    };
    built.expect("scripted flows build")
}

pub fn frame(shape: Shape, playing: bool) -> FrameContent {
    let (title, icon, measure) = match shape {
        Shape::Licences => ("Production Licences", widget_core::Icon::Factory, Some("Licensed Production")),
        Shape::Volunteers => ("Volunteers & Expeditionaries", widget_core::Icon::Flows, None),
        _ => ("Trade Flows", widget_core::Icon::Flows, Some("Resources")),
    };
    let trade = !matches!(shape, Shape::Licences | Shape::Volunteers);
    FrameContent {
        title: title.into(),
        icon: Some(icon.art()),
        summary: None,
        country: Some(CountryChip { label: "Top 10".into(), art: Some(widget_core::Icon::Globe.art()), count: Some(10), shown: None }),
        views: trade.then(|| ViewSwitch { label: format!("{title} view"), choices: vec!["Flows".into(), "Table".into(), "Matrix".into()], ids: Vec::new(), current: 0, icon }),
        time: Some(TimeChip::Live { playing }),
        editing: false,
        measure: measure.map(str::to_owned),
        busy: false,
        window: None,
        back: None,
        exported: None,
        expand: None,
        expand_key: None,
        expand_note: None,
        short: None,
        counted: None,
        campaign: None,
        pane: false,
    }
}

pub fn subject() -> Subject {
    Subject { subject: "these flows".into(), things: "partners".into(), loading_label: None, pinned: true }
}

pub fn hovered(shape: Shape) -> Option<FlowTarget> {
    match shape {
        Shape::HoverRibbon => Some(FlowTarget::Ribbon(End::Node("l:1".into()), End::Node("r:0".into()))),
        Shape::HoverNode => Some(FlowTarget::Node(End::Node("r:10".into()))),
        _ => None,
    }
}

pub struct FlowLive {
    pub shape: Shape,
    pub panel: Panel<Flow>,
    reading: i32,
}

impl FlowLive {
    pub fn new(shape: Shape, size: (f32, f32)) -> Self {
        widget_frame::install();
        Self { shape, panel: Panel::new(frame(shape, true), subject(), size), reading: i32::MIN }
    }

    pub fn step(&mut self, cx: &Ctx<'_>, hour: f64, clock: &Clock, fades: Fades, playing: bool) -> (Patch, bool) {
        let k = hour.floor() as i32;
        if k != self.reading {
            self.reading = k;
            let next = (clock.interval.is_finite() && clock.interval * 60.0 >= 1.0).then(|| model(self.shape, k + 1));
            self.panel.set_body(Body::Picture);
            self.panel.set_model(model(self.shape, k), next);
            self.panel.set_frame(frame(self.shape, playing));
        }
        let mut rebuilt = self.panel.rebuild(cx, fades);
        if let Some(t) = hovered(self.shape)
            && self.panel.state().list.hover.as_ref() != Some(&t)
            && let Some(at) = self.panel.scene().owned_points().into_iter().map(|(at, _)| at).find(|at| self.panel.over(*at) == Some(Target::Body(t.clone())))
        {
            self.panel.pointer_move(cx, at);
            rebuilt |= self.panel.rebuild(cx, fades);
        }
        self.panel.pose(cx, clock);
        (self.panel.patch(), rebuilt)
    }
}

pub fn single(shape: Shape, hour: i32, size: (f32, f32), mode: Mode, scale: f32, text: &TextSystem) -> Patch {
    let s = Scale::new(scale).expect("scale");
    let tokens = Tokens::resolve(Theme::built_in(mode), s);
    let styles = scene_style::FamilyStyles::at(s);
    let cx = Ctx::new(&tokens, &styles, text, crate::ctx_revision(mode, scale)).with_art(&Flags);
    let mut live = FlowLive::new(shape, size);
    live.step(&cx, f64::from(hour), &Clock::still(0.0), Fades::NONE, false).0
}

pub fn hour() -> i32 {
    JAN_1936 + 2000
}

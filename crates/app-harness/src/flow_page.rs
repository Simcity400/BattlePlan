use scene_marks::{Fades, Patch};
use scene_style::{Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use widget_core::body::Subject;
use widget_core::model::{Paint, Refusal, Valid};
use widget_core::value::{Bound, Reason};
use widget_core::{Art, Body, Clock, Ctx, Fixed, Format, FrameContent, NumberFormat, Panel, Target, Text, TextValue, TimeChip, Value};
use widget_flow::{End, Flow, FlowBuilder, FlowModel, FlowTarget, Side, Who};

use crate::family_page::{Flags, JAN_1936, NAMES, TAGS, wave};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Licences,
    TradeMany,
    TradeMissing,
    Volunteers,
    HoverRibbon,
    HoverNode,
}

pub const SHAPES: [Shape; 6] = [Shape::Licences, Shape::TradeMany, Shape::TradeMissing, Shape::Volunteers, Shape::HoverRibbon, Shape::HoverNode];

impl Shape {
    pub fn name(self) -> &'static str {
        match self {
            Shape::Licences => "handful",
            Shape::TradeMany => "others",
            Shape::TradeMissing => "missing_edge",
            Shape::Volunteers => "bipartite",
            Shape::HoverRibbon => "hover_ribbon",
            Shape::HoverNode => "hover_node",
        }
    }

    pub fn size(self) -> (f32, f32) {
        (640.0, 320.0)
    }
}

fn known(v: i64) -> Value {
    Value::known(Fixed::integer(i128::from(v)))
}

fn hundredths(v: i64) -> Value {
    Fixed::new(i128::from(v), 2).map_or(Value::Zero, |f| if v == 0 { Value::Zero } else { Value::known(f) })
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
    pub subject: usize,
    pub from: Vec<(usize, i64)>,
    pub to: Vec<(usize, i64)>,
}

pub fn licences(reply: &LicenceReply) -> Result<Valid<FlowModel>, Refusal> {
    let mut b = FlowBuilder::centred(reply.hour, "Licences", Format::Integer);
    b.headers("Licensed From", "Licensed To").others("other country", "other countries").joiner(" licenses to ").none("No production licences at this date.");
    let centre = format!("slot:{}", reply.subject);
    b.node(&centre, Side::Centre, country(reply.subject)).country(text(TAGS[reply.subject]));
    for &(e, n) in &reply.from {
        let k = format!("from:{e}");
        b.node(&k, Side::Left, country(e)).country(text(TAGS[e]));
        b.edge(&k, &centre, known(n));
    }
    for &(e, n) in &reply.to {
        let k = format!("to:{e}");
        b.node(&k, Side::Right, country(e)).country(text(TAGS[e]));
        b.edge(&centre, &k, known(n));
    }
    b.build()
}

pub struct TradeReply {
    pub hour: i32,
    pub subject: usize,
    pub resources: Vec<(&'static str, &'static str, u8)>,
    pub imports: Vec<(usize, Vec<Option<i64>>, Option<i64>)>,
    pub exports: Vec<(usize, Vec<Option<i64>>, Option<i64>)>,
}

pub fn trade(reply: &TradeReply) -> Result<Valid<FlowModel>, Refusal> {
    let mut b = FlowBuilder::centred(reply.hour, "Delivered a day", Format::Number(NumberFormat::new(2)));
    b.headers("Imports from", "Exports to").unit("per day").others("other partner", "other partners").none("No trade at this date.");
    for (key, name, ordinal) in &reply.resources {
        b.part(key, text(name), Some(Paint::Series(*ordinal)));
    }
    let centre = format!("slot:{}", reply.subject);
    b.node(&centre, Side::Centre, country(reply.subject));
    let unread = reason("A deal's daily delivery was not recorded at this hour");
    for (side, list) in [(Side::Left, &reply.imports), (Side::Right, &reply.exports)] {
        for (i, (e, amounts, total)) in list.iter().enumerate() {
            let k = format!("{}:{}", side.name(), i + 1);
            let who = if i < NAMES.len() { country(*e) } else { Who::named(&format!("{} {}", NAMES[*e], i / NAMES.len() + 1)).paint(Paint::Series(*e as u8)) };
            let n = b.node(&k, side, who).country(text(TAGS[*e]));
            if let Some(t) = total {
                n.total(hundredths(*t));
            }
            let sum: Option<i64> = amounts.iter().copied().sum();
            let amount = match sum {
                Some(s) => hundredths(s),
                None => Value::NotRecorded(unread.clone()),
            };
            let (from, to) = if side == Side::Left { (k.clone(), centre.clone()) } else { (centre.clone(), k.clone()) };
            let mut edge = b.edge(&from, &to, amount);
            for ((key, _, _), a) in reply.resources.iter().zip(amounts) {
                edge = edge.part(key, a.map_or_else(|| Value::NotRecorded(unread.clone()), hundredths));
            }
        }
    }
    b.build()
}

pub struct VolunteerReply {
    pub hour: i32,
    pub links: Vec<(usize, usize, Option<i64>)>,
    pub hosted: Vec<(usize, Value)>,
}

pub fn volunteers(reply: &VolunteerReply) -> Result<Valid<FlowModel>, Refusal> {
    let mut b = FlowBuilder::bipartite(reply.hour, "Divisions", Format::Integer);
    b.headers("Senders", "Hosts").unit("divisions").others("other country", "other countries").none("No volunteers or expeditionary forces at this date.");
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
        let n = b.node(&format!("h:{e}"), Side::Right, country(e));
        if let Some((_, v)) = reply.hosted.iter().find(|h| h.0 == e) {
            n.total(v.clone());
        }
    }
    for &(s, h, n) in &reply.links {
        b.edge(&format!("s:{s}"), &format!("h:{h}"), n.map_or_else(|| Value::NotRecorded(reason("This expeditionary force was not read at this hour.")), known));
    }
    b.build()
}

fn licence_reply(hour: i32) -> LicenceReply {
    LicenceReply { hour, subject: 0, from: vec![(1, wave(1, hour, 4.0)), (2, wave(2, hour, 3.0)), (6, 1)], to: vec![(3, wave(3, hour, 5.0)), (4, wave(4, hour, 2.0)), (7, wave(7, hour, 2.0)), (9, 1)] }
}

fn resources() -> Vec<(&'static str, &'static str, u8)> {
    vec![("oil", "Oil", 0), ("steel", "Steel", 1), ("rubber", "Rubber", 2)]
}

fn trade_reply(hour: i32, partners: usize, missing: bool) -> TradeReply {
    let amounts = |e: usize, k: usize| -> Vec<Option<i64>> {
        (0..3).map(|r| if missing && e == 2 && r == 1 { None } else { Some(wave(e * 3 + r, hour, (2400 / (k + 1)) as f64 * [1.0, 0.6, 0.3][r])) }).collect()
    };
    let imports: Vec<(usize, Vec<Option<i64>>, Option<i64>)> = (1..=partners).map(|e| {
        let a = amounts(e % NAMES.len(), e);
        let total = (missing && e == 1).then(|| a.iter().flatten().sum::<i64>() + 180);
        (e % NAMES.len(), a, total)
    }).collect();
    let exports = (0..3).map(|k| (10 + k, amounts(10 + k, k + 1), None)).collect();
    TradeReply { hour, subject: 0, resources: resources(), imports, exports }
}

fn volunteer_reply(hour: i32) -> VolunteerReply {
    VolunteerReply {
        hour,
        links: vec![(1, 5, Some(wave(1, hour, 6.0))), (2, 5, Some(wave(2, hour, 3.0))), (2, 6, Some(wave(3, hour, 4.0))), (3, 7, None), (8, 6, Some(2))],
        hosted: vec![(5, Value::partial(Fixed::integer(14), reason("One host's divisions were not read."), Bound::AtLeast))],
    }
}

pub fn model(shape: Shape, hour: i32) -> Valid<FlowModel> {
    let built = match shape {
        Shape::Licences | Shape::HoverNode => licences(&licence_reply(hour)),
        Shape::TradeMany => trade(&trade_reply(hour, 26, false)),
        Shape::TradeMissing | Shape::HoverRibbon => trade(&trade_reply(hour, 4, true)),
        Shape::Volunteers => volunteers(&volunteer_reply(hour)),
    };
    built.expect("scripted flows build")
}

pub fn frame(shape: Shape, playing: bool) -> FrameContent {
    let (title, summary, icon) = match shape {
        Shape::Licences | Shape::HoverNode => ("Production licences", "Arvenia", widget_core::Icon::Factory),
        Shape::TradeMany | Shape::TradeMissing | Shape::HoverRibbon => ("Trade flows", "Arvenia", widget_core::Icon::Flows),
        Shape::Volunteers => ("Volunteers & expeditionaries", "Every country", widget_core::Icon::Flows),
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

pub fn subject() -> Subject {
    Subject { subject: "these flows".into(), things: "partners".into(), loading_label: None, pinned: true }
}

pub fn hovered(shape: Shape) -> Option<FlowTarget> {
    match shape {
        Shape::HoverRibbon => Some(FlowTarget::Ribbon(End::Node("left:1".into()), End::Node("slot:0".into()))),
        Shape::HoverNode => Some(FlowTarget::Node(End::Node("to:3".into()))),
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

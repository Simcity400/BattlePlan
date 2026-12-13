use scene_marks::{Fades, Patch};
use scene_style::{Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use widget_heat::breakdown::{Breakdown, BreakdownBuilder, BreakdownModel, BreakdownState, Form, Step, Who, child_key};
use widget_core::body::Subject;
use widget_core::model::{Paint, Refusal, Valid};
use widget_core::value::{Bound, Reason};
use widget_core::{Art, Body, Clock, Ctx, Fixed, Format, FrameContent, Panel, Text, TextValue, TimeChip, Value};

use crate::family_page::{Flags, JAN_1936, NAMES, TAGS, wave};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    SpendingRing,
    TerritoryRing,
    TerritoryMosaic,
    CasualtyParts,
    DockyardLowerBound,
    TerritoryMissing,
    NarrowRing,
    DrilledParts,
    TinyParts,
}

pub const SHAPES: [Shape; 9] = [Shape::SpendingRing, Shape::TerritoryRing, Shape::TerritoryMosaic, Shape::CasualtyParts, Shape::DockyardLowerBound, Shape::TerritoryMissing, Shape::NarrowRing, Shape::DrilledParts, Shape::TinyParts];

impl Shape {
    pub fn name(self) -> &'static str {
        match self {
            Shape::SpendingRing => "ring_children",
            Shape::TerritoryRing => "ring_plain",
            Shape::TerritoryMosaic => "mosaic",
            Shape::CasualtyParts => "parts",
            Shape::DockyardLowerBound => "lower_bound",
            Shape::TerritoryMissing => "missing_part",
            Shape::NarrowRing => "narrow",
            Shape::DrilledParts => "drilled",
            Shape::TinyParts => "tiny",
        }
    }

    pub fn size(self) -> (f32, f32) {
        match self {
            Shape::NarrowRing => (300.0, 240.0),
            Shape::TinyParts => (220.0, 240.0),
            _ => (560.0, 300.0),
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

pub struct SpendItem {
    pub key: String,
    pub name: String,
    pub ordinal: u8,
    pub amount: Option<i64>,
    pub children: Vec<(String, String, u8, i64)>,
}

pub struct PowerSpendingReply {
    pub hour: i32,
    pub from: String,
    pub total: Option<i64>,
    pub unrecorded_hours: u32,
    pub gained: Option<i64>,
    pub items: Vec<SpendItem>,
}

pub fn power_spending(reply: &PowerSpendingReply, form: Form) -> Result<Valid<BreakdownModel>, Refusal> {
    let mut b = BreakdownBuilder::new(reply.hour, form, "Spent", Format::Integer);
    let whole = match (reply.total, reply.unrecorded_hours) {
        (Some(t), 0) => known(t),
        (Some(t), n) => Value::partial(Fixed::integer(i128::from(t)), reason(&format!("Spending was not recorded for {n} hours.")), Bound::Partial),
        (None, _) => Value::NotRecorded(reason("Spending was not recorded.")),
    };
    b.title("Political Power Spending").whole(whole).unit("PP").since(&reply.from, "Power spending is counted from the last load.");
    let _ = reply.gained;
    for it in &reply.items {
        let value = it.amount.map_or_else(|| Value::NotRecorded(reason(&format!("{} was not recorded.", it.name))), known);
        let who = if it.key == "other" { Who::unpainted(text(&it.name)) } else { Who::named(&it.name, Paint::Series(it.ordinal)) };
        b.part(&it.key, who, value).title(&format!("{} \u{b7} Political Power", it.name));
        for (k, n, _, v) in &it.children {
            b.child(&it.key, k, Who::unpainted(text(n)), known(*v));
        }
    }
    b.build()
}

pub struct TerritoryReply {
    pub hour: i32,
    pub holders: Vec<(usize, Option<i64>)>,
    pub unheld: i64,
    pub total: i64,
}

pub fn territory(reply: &TerritoryReply, form: Form) -> Result<Valid<BreakdownModel>, Refusal> {
    let mut b = BreakdownBuilder::new(reply.hour, form, "Controlled", Format::Integer);
    b.title("Territory").whole(known(reply.total)).unit("States");
    for &(e, states) in &reply.holders {
        let value = states.map_or_else(|| Value::NotRecorded(reason(&format!("{} was not read at this hour.", NAMES[e]))), known);
        let who = Who::named(NAMES[e], Paint::Series(e as u8));
        let who = if e % 5 == 4 { who } else { who.art(Art::new(format!("flag:{e}"), TAGS[e])) };
        b.part(&format!("slot:{e}"), who, value).country(TAGS[e]).title(&format!("{} Territory", NAMES[e]));
    }
    if reply.unheld > 0 {
        b.part("~unheld", Who::unpainted(text("Held By No Country")), known(reply.unheld)).rest();
    }
    b.build()
}

pub struct CasualtyReply {
    pub hour: i32,
    pub wars: Vec<(String, Vec<(usize, i64)>)>,
    pub unread_war: Option<String>,
}

pub fn casualties(reply: &CasualtyReply, form: Form) -> Result<Valid<BreakdownModel>, Refusal> {
    let mut b = BreakdownBuilder::new(reply.hour, form, "Lost", Format::Integer);
    let read: i64 = reply.wars.iter().flat_map(|(_, e)| e.iter().map(|(_, v)| *v)).sum();
    let whole = match &reply.unread_war {
        Some(w) => Value::partial(Fixed::integer(i128::from(read)), reason(&format!("{w} was not read."), ), Bound::AtLeast),
        None => known(read),
    };
    b.title("Casualties Breakdown").whole(whole).unit("Casualties");
    for (i, (war, enemies)) in reply.wars.iter().enumerate() {
        let key = format!("war:{i}");
        let sum: i64 = enemies.iter().map(|(_, v)| v).sum();
        b.part(&key, Who::unpainted(text(war)), known(sum)).title(&format!("{war} Casualties"));
        for &(e, v) in enemies {
            b.child(&key, &format!("slot:{e}"), Who::named(NAMES[e], Paint::Series(e as u8)).art(Art::new(format!("flag:{e}"), TAGS[e])), known(v)).country(TAGS[e]);
        }
    }
    if let Some(w) = &reply.unread_war {
        b.part("war:unread", Who::named(w, Paint::Series(9)), Value::NotRecorded(reason(&format!("{w} was not read."))));
    }
    b.build()
}

fn spending_reply(hour: i32, total_missing: bool) -> PowerSpendingReply {
    let d = |k: usize, base: f64| wave(k, hour, base);
    let (a, b2, c) = (d(1, 90.0), d(2, 60.0), d(3, 40.0));
    let items = vec![
        SpendItem { key: "daily".into(), name: "Daily Costs".into(), ordinal: 3, amount: Some(d(0, 320.0)), children: Vec::new() },
        SpendItem { key: "decisions".into(), name: "Decisions".into(), ordinal: 0, amount: Some(a + b2 + c), children: vec![("plan".into(), "War plans".into(), 0, a), ("trade".into(), "Trade deals".into(), 1, b2), ("ports".into(), "Port works".into(), 2, c)] },
        SpendItem { key: "advisors".into(), name: "Advisors".into(), ordinal: 1, amount: Some(d(4, 140.0)), children: Vec::new() },
        SpendItem { key: "focus".into(), name: "National focus".into(), ordinal: 2, amount: Some(d(5, 210.0)), children: Vec::new() },
        SpendItem { key: "other".into(), name: "Other".into(), ordinal: 9, amount: Some(d(6, 12.0)), children: Vec::new() },
    ];
    let total: i64 = items.iter().filter_map(|i| i.amount).sum();
    PowerSpendingReply { hour, from: "1 Jan 1936".into(), total: (!total_missing).then_some(total), unrecorded_hours: 0, gained: Some(total + d(7, 50.0)), items }
}

fn territory_reply(hour: i32, unread: Option<usize>) -> TerritoryReply {
    let holders: Vec<(usize, Option<i64>)> = (0..7).map(|e| (e, (Some(e) != unread).then(|| wave(e, hour, 14.0)))).collect();
    let unheld = wave(11, hour, 4.0);
    let read: i64 = holders.iter().filter_map(|h| h.1).sum();
    let extra = unread.map_or(0, |e| wave(e, hour, 14.0));
    TerritoryReply { hour, holders, unheld, total: read + unheld + extra }
}

fn casualty_reply(hour: i32) -> CasualtyReply {
    let wars = vec![
        ("Arvenian War".to_owned(), vec![(1, wave(1, hour, 9000.0)), (2, wave(2, hour, 4200.0)), (5, wave(5, hour, 1800.0))]),
        ("Belmar Crisis".to_owned(), vec![(6, wave(6, hour, 5200.0))]),
        ("Cordia Liberation".to_owned(), vec![(7, wave(7, hour, 2600.0)), (8, wave(8, hour, 700.0))]),
    ];
    CasualtyReply { hour, wars, unread_war: None }
}

fn dockyard(hour: i32) -> Result<Valid<BreakdownModel>, Refusal> {
    let mut b = BreakdownBuilder::new(hour, Form::Ring, "Used", Format::Integer);
    let repairs = wave(2, hour, 211.0);
    b.title("Dockyard Spending").whole(Value::partial(Fixed::integer(i128::from(repairs)), reason("New ships and refits were not recorded."), Bound::AtLeast)).unit("IC");
    b.part("repair", Who::named("Repairs", Paint::Series(2)), known(repairs));
    b.part("new", Who::named("New ships", Paint::Series(0)), Value::NotRecorded(reason("Spending on new ships was not recorded.")));
    b.part("refit", Who::named("Refits", Paint::Series(1)), Value::NotRecorded(reason("Spending on refits was not recorded.")));
    b.build()
}

pub fn model(shape: Shape, hour: i32) -> Valid<BreakdownModel> {
    let built = match shape {
        Shape::SpendingRing | Shape::NarrowRing => power_spending(&spending_reply(hour, false), Form::Ring),
        Shape::TerritoryRing => territory(&territory_reply(hour, None), Form::Ring),
        Shape::TerritoryMosaic => territory(&territory_reply(hour, None), Form::Mosaic),
        Shape::CasualtyParts | Shape::DrilledParts | Shape::TinyParts => casualties(&casualty_reply(hour), Form::Parts),
        Shape::DockyardLowerBound => dockyard(hour),
        Shape::TerritoryMissing => territory(&territory_reply(hour, Some(1)), Form::Mosaic),
    };
    built.expect("scripted breakdowns build")
}

pub fn frame(shape: Shape, playing: bool) -> FrameContent {
    let (title, _summary, icon) = match shape {
        Shape::SpendingRing | Shape::NarrowRing => ("Political Power Spending", "By purpose", widget_core::Icon::Sunburst),
        Shape::TerritoryRing | Shape::TerritoryMosaic | Shape::TerritoryMissing => ("Territory", "States", widget_core::Icon::Sunburst),
        Shape::CasualtyParts | Shape::DrilledParts | Shape::TinyParts => ("Casualties Breakdown", "By war", widget_core::Icon::Sunburst),
        Shape::DockyardLowerBound => ("Dockyard Spending", "By purpose", widget_core::Icon::Sunburst),
    };
    FrameContent {
        title: title.into(),
        icon: Some(icon.art()),
        summary: None,
        country: None,
        views: None,
        time: Some(TimeChip::Live { playing }),
        editing: false,
        measure: None,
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
    Subject { subject: "this breakdown".into(), things: "parts".into(), loading_label: None, pinned: true }
}

pub struct BreakdownLive {
    pub shape: Shape,
    pub panel: Panel<Breakdown>,
    reading: i32,
}

impl BreakdownLive {
    pub fn new(shape: Shape, size: (f32, f32)) -> Self {
        widget_frame::install();
        let mut panel = Panel::new(frame(shape, true), subject(), size);
        if shape == Shape::DrilledParts {
            panel.set_state(BreakdownState { path: vec![Step::Row(widget_core::model::RowKey::from("war:0"))], ..BreakdownState::default() });
        }
        Self { shape, panel, reading: i32::MIN }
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
        let rebuilt = self.panel.rebuild(cx, fades);
        self.panel.pose(cx, clock);
        (self.panel.patch(), rebuilt)
    }
}

pub fn single(shape: Shape, hour: i32, size: (f32, f32), mode: Mode, scale: f32, text: &TextSystem) -> Patch {
    let s = Scale::new(scale).expect("scale");
    let tokens = Tokens::resolve(Theme::built_in(mode), s);
    let styles = scene_style::FamilyStyles::at(s);
    let cx = Ctx::new(&tokens, &styles, text, crate::ctx_revision(mode, scale)).with_art(&Flags);
    let mut live = BreakdownLive::new(shape, size);
    live.step(&cx, f64::from(hour), &Clock::still(0.0), Fades::NONE, false).0
}

pub fn hour() -> i32 {
    JAN_1936 + 2000
}

pub fn key_of(parent: &str, child: &str) -> String {
    child_key(parent, child)
}

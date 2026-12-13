use scene_marks::{ArtId, Fades, Patch, Point, RampId, Rect};
use scene_render::{Layer, Placement};
use scene_style::{FamilyStyles, Mode, RampKind, Scale, Theme, Tokens};
use scene_text::TextSystem;
use widget_core::body::Subject;
use widget_core::model::{Paint, Refusal, Valid};
use widget_core::value::Reason;
use widget_core::{Art, Body, Clock, Ctx, FrameContent, Panel, Text, TextValue, TimeChip};
use widget_timeline::{Since, Timeline, TimelineBuilder, TimelineModel, Until};

use crate::Look;
use crate::family_page::{Flags, JAN_1936, NAMES, TAGS, look};
use crate::page::{PageConfig, StepStats};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimelineKind {
    Dense,
    Compact,
    Ongoing,
    Gap,
    LongLabels,
    Zoomed,
}

pub const TIMELINES: [TimelineKind; 6] = [TimelineKind::Dense, TimelineKind::Compact, TimelineKind::Ongoing, TimelineKind::Gap, TimelineKind::LongLabels, TimelineKind::Zoomed];

pub const DAY: i32 = 24;
pub const YEAR: i32 = 24 * 365;
pub const SHOWN_AT: i32 = JAN_1936 + 3 * YEAR + 100 * DAY;

fn text(s: &str) -> TextValue {
    TextValue::Known(Text::new(s).expect("text"))
}

fn reason(s: &str) -> Reason {
    Reason::new(s).expect("reason")
}

fn flag(e: usize) -> Art {
    Art::new(format!("flag:{e}"), TAGS[e])
}

pub struct War {
    pub key: String,
    pub name: String,
    pub attacker: usize,
    pub defender: usize,
    pub start: i32,
    pub end: Option<i32>,
    pub outcome: Option<String>,
}

pub fn wars_gantt(hour: i32, wars: &[War]) -> Result<Valid<TimelineModel>, Refusal> {
    let mut b = TimelineBuilder::new(hour, JAN_1936);
    b.empty(Text::new("No wars yet.").expect("text"));
    for w in wars.iter().filter(|w| w.start <= hour) {
        let outcome = match (&w.outcome, w.end) {
            (Some(o), Some(e)) if e <= hour => text(o),
            _ => text("Ongoing"),
        };
        b.lane(&w.key, text(&w.name)).flag(flag(w.attacker)).pair(text(NAMES[w.defender]), Some(flag(w.defender))).outcome(outcome);
        let end = w.end.filter(|&e| e <= hour);
        b.run(&w.key, "war", w.start, end).label(text(&w.name)).paint(Paint::Series(u8::try_from(w.attacker).unwrap_or(0)));
    }
    b.build()
}

pub struct Holding {
    pub idea: Option<String>,
    pub start: i32,
    pub end: Option<i32>,
}

pub struct Slot {
    pub key: String,
    pub name: String,
    pub holdings: Vec<Holding>,
}

pub fn idea_timeline(hour: i32, slots: &[Slot], gaps: &[(i32, i32)], compact: bool) -> Result<Valid<TimelineModel>, Refusal> {
    let mut b = TimelineBuilder::new(hour, JAN_1936);
    if compact {
        b.compact();
    }
    let unread = |h: i32| gaps.iter().any(|&(f, l)| f <= h && h <= l);
    for &(f, l) in gaps.iter().filter(|g| g.0 <= hour) {
        b.gap(f, Some(l.min(hour)), widget_core::model::Darkness::Blind, reason("The ideas were not read during these days."));
    }
    let unnamed = reason("The idea's name is not in this recording.");
    for s in slots {
        let current = s.holdings.iter().rev().find(|h| h.start <= hour);
        let sub = match current.and_then(|h| h.idea.as_deref()) {
            Some(n) => text(n),
            None => TextValue::NotRecorded(unnamed.clone()),
        };
        b.lane(&s.key, text(&s.name)).sub(sub);
        for (i, h) in s.holdings.iter().enumerate().filter(|(_, h)| h.start <= hour) {
            let end = h.end.filter(|&e| e <= hour);
            let label = h.idea.as_deref().map_or_else(|| TextValue::NotRecorded(unnamed.clone()), text);
            let since = if h.start == JAN_1936 {
                Since::HeldBefore
            } else if unread(h.start - 1) {
                Since::By
            } else {
                Since::Seen
            };
            let until = if end.is_some_and(|e| unread(e + 1)) { Until::Unseen } else { Until::Seen };
            b.run(&s.key, &i.to_string(), h.start, end).label(label).paint(Paint::Series(u8::try_from(i % 20).unwrap_or(0))).since(since).until(until);
        }
    }
    b.build()
}

pub struct Bond {
    pub overlord: usize,
    pub subject: usize,
    pub kind: String,
    pub since: i32,
    pub until: Option<i32>,
}

pub fn subjects(hour: i32, bonds: &[Bond]) -> Result<Valid<TimelineModel>, Refusal> {
    let mut b = TimelineBuilder::new(hour, JAN_1936);
    let mut lords: Vec<usize> = bonds.iter().map(|x| x.overlord).collect();
    lords.dedup();
    for lord in lords {
        let key = format!("lord:{}", TAGS[lord]);
        b.group(&key, text(NAMES[lord])).flag(flag(lord)).opens(true);
        let mine: Vec<&Bond> = bonds.iter().filter(|x| x.overlord == lord && x.since <= hour).collect();
        if let Some(first) = mine.iter().map(|x| x.since).min() {
            b.run(&key, "overlord", first, None).paint(Paint::Series(u8::try_from(lord).unwrap_or(0)));
        }
        for x in mine {
            let sub_key = format!("{}>{}", TAGS[lord], TAGS[x.subject]);
            b.lane(&sub_key, text(NAMES[x.subject])).flag(flag(x.subject)).sub(text(&x.kind)).within(&key);
            let end = x.until.filter(|&e| e <= hour);
            b.run(&sub_key, "bond", x.since, end).label(text(&x.kind)).paint(Paint::Series(u8::try_from(lord).unwrap_or(0)));
            if end.is_some() {
                b.event(&sub_key, "released", end.unwrap_or(hour)).label(text("Released")).paint(Paint::Series(u8::try_from(x.subject).unwrap_or(0)));
            }
        }
    }
    b.build()
}

fn war(key: &str, name: &str, attacker: usize, defender: usize, start: i32, end: Option<i32>, outcome: Option<&str>) -> War {
    War { key: key.into(), name: name.into(), attacker, defender, start, end, outcome: outcome.map(str::to_owned) }
}

fn wars_data(long: bool) -> Vec<War> {
    let at = |years: i32, days: i32| JAN_1936 + years * YEAR + days * DAY;
    if long {
        return vec![
            war("w1", "The Great Northern Succession War of the Arvenian Crown", 0, 1, at(0, 40), Some(at(1, 20)), Some("White peace after the Treaty of Lorvane")),
            war("w2", "Galdric Liberation", 6, 11, at(1, 200), Some(at(1, 260)), Some("Galdra annexed")),
            war("w3", "War over the Morvane Straits and the Southern Isles", 12, 2, at(2, 100), None, None),
        ];
    }
    vec![
        war("w1", "Northern War", 0, 1, at(0, 40), Some(at(1, 20)), Some("White peace")),
        war("w2", "Galdric War", 6, 11, at(1, 200), Some(at(1, 260)), Some("Annexed")),
        war("w3", "Straits War", 12, 2, at(2, 100), None, None),
        war("w4", "Eastern War", 4, 9, at(2, 300), None, None),
        war("w5", "Isles War", 15, 3, at(3, 30), None, None),
    ]
}

fn slots_data() -> Vec<Slot> {
    let at = |years: i32, days: i32| JAN_1936 + years * YEAR + days * DAY;
    vec![
        Slot { key: "economy".into(), name: "Economy law".into(), holdings: vec![
            Holding { idea: Some("Civilian Economy".into()), start: JAN_1936, end: Some(at(1, 30)) },
            Holding { idea: Some("Partial Mobilisation".into()), start: at(1, 31), end: Some(at(2, 160)) },
            Holding { idea: Some("War Economy".into()), start: at(2, 161), end: None },
        ] },
        Slot { key: "trade".into(), name: "Trade law".into(), holdings: vec![
            Holding { idea: Some("Export Focus".into()), start: JAN_1936, end: Some(at(2, 99)) },
            Holding { idea: None, start: at(2, 131), end: None },
        ] },
        Slot { key: "conscription".into(), name: "Conscription law".into(), holdings: vec![
            Holding { idea: Some("Volunteer Only".into()), start: JAN_1936, end: Some(at(0, 300)) },
            Holding { idea: Some("Limited Conscription".into()), start: at(0, 301), end: None },
        ] },
        Slot { key: "advisor".into(), name: "Political advisor".into(), holdings: vec![
            Holding { idea: Some("Silent Workhorse".into()), start: at(0, 90), end: Some(at(0, 95)) },
            Holding { idea: Some("Silent Workhorse".into()), start: at(0, 96), end: Some(at(0, 99)) },
            Holding { idea: Some("Popular Figurehead".into()), start: at(1, 180), end: None },
        ] },
    ]
}

fn bonds_data() -> Vec<Bond> {
    let at = |years: i32, days: i32| JAN_1936 + years * YEAR + days * DAY;
    let mut out = Vec::new();
    for (k, lord) in [0usize, 5, 10, 15, 7, 12].into_iter().enumerate() {
        for j in 0..2 {
            let subject = (lord + 1 + j * 2) % NAMES.len();
            let since = at(0, 30 + i32::try_from(k * 40 + j * 70).unwrap_or(0));
            let until = (j == 1 && k % 2 == 0).then(|| at(2, 40 + i32::try_from(k * 10).unwrap_or(0)));
            out.push(Bond { overlord: lord, subject, kind: if j == 0 { "Dominion".into() } else { "Puppet".into() }, since, until });
        }
    }
    out
}

pub fn model(kind: TimelineKind, hour: i32) -> Valid<TimelineModel> {
    let gap = (JAN_1936 + 2 * YEAR + 100 * DAY, JAN_1936 + 2 * YEAR + 130 * DAY);
    let built = match kind {
        TimelineKind::Dense => subjects(hour, &bonds_data()),
        TimelineKind::Compact => idea_timeline(hour, &slots_data(), &[], true),
        TimelineKind::Ongoing | TimelineKind::Zoomed => wars_gantt(hour, &wars_data(false)),
        TimelineKind::Gap => idea_timeline(hour, &slots_data(), &[gap], false),
        TimelineKind::LongLabels => wars_gantt(hour, &wars_data(true)),
    };
    built.expect("scripted timelines build")
}

pub fn frame(kind: TimelineKind, playing: bool) -> FrameContent {
    let (title, summary, icon) = match kind {
        TimelineKind::Dense => ("Subjects", "6 overlords", widget_core::Icon::Hierarchy),
        TimelineKind::Compact => ("Idea timeline", "Laws and advisors", widget_core::Icon::Layers),
        TimelineKind::Ongoing => ("Wars", "3 ongoing", widget_core::Icon::Shield),
        TimelineKind::Gap => ("Idea timeline", "Partly recorded", widget_core::Icon::Layers),
        TimelineKind::LongLabels => ("Wars", "3 wars", widget_core::Icon::Shield),
        TimelineKind::Zoomed => ("Wars", "Last half year", widget_core::Icon::Shield),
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
    Subject { subject: "this timeline".into(), things: "lanes".into(), loading_label: None, pinned: true }
}

pub struct TimelineLive {
    pub kind: TimelineKind,
    pub panel: Panel<Timeline>,
    reading: i32,
    zoomed: bool,
}

impl TimelineLive {
    pub fn new(kind: TimelineKind, size: (f32, f32)) -> Self {
        widget_frame::install();
        let mut panel = Panel::new(frame(kind, true), subject(), size);
        panel.set_body(Body::Picture);
        Self { kind, panel, reading: i32::MIN, zoomed: false }
    }

    pub fn step(&mut self, cx: &Ctx<'_>, hour: f64, clock: &Clock, fades: Fades, playing: bool) -> (Patch, bool) {
        let k = hour.floor() as i32;
        if k != self.reading {
            self.reading = k;
            let next = (clock.interval.is_finite() && clock.interval * 60.0 >= 1.0).then(|| model(self.kind, k + 1));
            self.panel.set_model(model(self.kind, k), next);
            self.panel.set_frame(frame(self.kind, playing));
        }
        if self.kind == TimelineKind::Zoomed && !self.zoomed {
            self.panel.rebuild(cx, fades);
            if let Some(l) = self.panel.layout() {
                let at = Point::new(l.geo.plot.1 - 1.0, l.geo.axis.centre().y);
                for _ in 0..3 {
                    let _ = self.panel.wheel(cx, at, Point::new(0.0, -1.0), widget_core::Step::Free);
                }
                self.zoomed = true;
            }
        }
        let rebuilt = self.panel.rebuild(cx, fades);
        self.panel.pose(cx, clock);
        (self.panel.patch(), rebuilt)
    }
}

pub fn single(kind: TimelineKind, hour: i32, size: (f32, f32), mode: Mode, scale: f32, text: &TextSystem) -> Patch {
    let s = Scale::new(scale).expect("scale");
    let tokens = Tokens::resolve(Theme::built_in(mode), s);
    let styles = FamilyStyles::at(s);
    let cx = Ctx::new(&tokens, &styles, text, crate::ctx_revision(mode, scale)).with_art(&Flags);
    let mut live = TimelineLive::new(kind, size);
    live.step(&cx, f64::from(hour), &Clock::still(0.0), Fades::NONE, false).0
}

pub struct TimelinePage {
    pub cfg: PageConfig,
    pub tokens: Tokens,
    pub styles: FamilyStyles,
    pub widgets: Vec<(Placement, TimelineLive)>,
    pub hour: f64,
}

impl TimelinePage {
    pub fn new(cfg: PageConfig) -> Self {
        let scale = Scale::new(cfg.scale).expect("positive scale");
        let tokens = Tokens::resolve(Theme::built_in(cfg.mode), scale);
        let styles = FamilyStyles::at(scale);
        let cols = 3usize;
        let rows = TIMELINES.len().div_ceil(cols);
        let (pw, ph) = (cfg.size.0 as f32, cfg.size.1 as f32);
        let gap = (styles.frame.body_pad_x * cfg.scale).round();
        let cw = ((pw - gap * (cols as f32 + 1.0)) / cols as f32).floor();
        let rh = ((ph - gap * (rows as f32 + 1.0)) / rows as f32).floor();
        let widgets = TIMELINES
            .iter()
            .enumerate()
            .map(|(i, &kind)| {
                let (c, r) = ((i % cols) as f32, (i / cols) as f32);
                let (x, y) = ((gap + c * (cw + gap)).round(), (gap + r * (rh + gap)).round());
                (Placement { rect: Rect::new(x, y, x + cw, y + rh), layer: Layer::Page }, TimelineLive::new(kind, (cw, rh)))
            })
            .collect();
        TimelinePage { cfg, tokens, styles, widgets, hour: f64::from(SHOWN_AT) }
    }

    pub fn step(&mut self, dt: f64, text: &TextSystem, mut out: impl FnMut(usize, &Placement, Patch)) -> StepStats {
        self.hour += dt * self.cfg.hours_per_second;
        let cx = Ctx::new(&self.tokens, &self.styles, text, crate::ctx_revision(self.cfg.mode, self.cfg.scale)).with_art(&Flags);
        let interval = (1.0 / self.cfg.hours_per_second) as f32;
        let clock = Clock { dt: dt as f32, fraction: self.hour.fract() as f32, interval, playing: true, reduced: false, reset: false };
        let fades = crate::family_page::fades(&self.tokens, interval);
        let mut stats = StepStats::default();
        for (i, (placement, live)) in self.widgets.iter_mut().enumerate() {
            let (p, rebuilt) = live.step(&cx, self.hour, &clock, fades, true);
            stats.rebuilt += usize::from(rebuilt);
            stats.marks += live.panel.scene().mark_count();
            stats.records += live.panel.scene().record_count();
            out(i, placement, p);
        }
        stats
    }
}

impl crate::Page for TimelinePage {
    fn look(&self) -> Look {
        look(&self.tokens)
    }

    fn ramps(&self) -> Vec<(RampId, &scene_style::Ramp)> {
        vec![(crate::page::SEQUENTIAL, self.tokens.ramp(RampKind::Sequential)), (crate::page::DIVERGING, self.tokens.ramp(RampKind::Diverging))]
    }

    fn flags(&self) -> Vec<(ArtId, u32, u32, Vec<u8>)> {
        crate::family_page::flags(&self.styles, &self.tokens)
    }

    fn placements(&self) -> Vec<Placement> {
        self.widgets.iter().map(|(p, _)| *p).collect()
    }

    fn step(&mut self, dt: f64, text: &TextSystem, out: &mut dyn FnMut(usize, &Placement, Patch)) -> StepStats {
        TimelinePage::step(self, dt, text, out)
    }
}

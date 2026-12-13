use scene_marks::{ArtId, Fades, Patch, RampId, Rect};
use scene_render::{Layer, Placement};
use scene_style::{FamilyStyles, Mode, RampKind, Scale, Theme, Tokens};
use scene_text::TextSystem;
use widget_core::body::Subject;
use widget_core::value::{Bound, Reason};
use widget_core::{Art, Body, Clock, Ctx, Fixed, Format, FrameContent, NumberFormat, Panel, Percent, Text, TextValue, TimeChip, Value};
use widget_core::model::{Refusal, Valid};
use widget_card::meter::{Figure, MeterBuilder, MeterModel, Meters, Who};

use crate::Look;
use crate::family_page::{Flags, JAN_1936, NAMES, TAGS, look, wave};
use crate::page::{PageConfig, StepStats};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeterKind {
    Plain,
    Thresholds,
    LowerBound,
    Missing,
    OverMax,
    Compact,
}

pub const METERS: [MeterKind; 6] = [MeterKind::Plain, MeterKind::Thresholds, MeterKind::LowerBound, MeterKind::Missing, MeterKind::OverMax, MeterKind::Compact];

fn reason(r: &str) -> Reason {
    Reason::new(r).expect("reason")
}

fn text(s: &str) -> TextValue {
    TextValue::Known(Text::new(s).expect("text"))
}

fn known(v: i64) -> Value {
    Value::known(Fixed::integer(i128::from(v)))
}

fn fraction(thousandths: i64) -> Value {
    Value::known(Fixed::new(i128::from(thousandths), 3).expect("a fraction"))
}

fn whole() -> Value {
    Value::known(Fixed::integer(1))
}

fn percent() -> Format {
    Format::Number(NumberFormat::new(0).percent(Percent::Fraction))
}

fn flag(e: usize) -> Who {
    Who::named(NAMES[e]).art(Art::new(format!("flag:{e}"), TAGS[e]))
}

pub struct ResearchSlot {
    pub technology: Option<(String, String, String)>,
    pub progress_thousandths: Option<i64>,
    pub note: Option<String>,
    pub unread: Option<String>,
}

pub fn active_research(hour: i32, slots: &[ResearchSlot]) -> Result<Valid<MeterModel>, Refusal> {
    let mut b = MeterBuilder::new(hour, "Progress", Format::Number(NumberFormat::new(2).percent(Percent::Fraction)));
    b.pictures().note_label("Time");
    let researching = slots.iter().filter(|s| s.technology.is_some()).count();
    let count = format!("{researching} of {} slots", slots.len());
    b.section("researching", text("Researching")).count(text(&count));
    for (i, s) in slots.iter().enumerate() {
        let key = format!("slot{i}");
        let (who, value) = match (&s.technology, &s.unread) {
            (_, Some(why)) => (Who::new(TextValue::NotRecorded(reason(why))), Value::NotRecorded(reason(why))),
            (Some((token, name, _)), None) => (Who::named(name).art(Art::new(format!("tech:{token}"), name.chars().take(3).collect::<String>())), s.progress_thousandths.map_or_else(|| Value::NotRecorded(reason("Progress is not recorded for this slot.")), fraction)),
            (None, None) => (Who::named("Idle"), Value::NotApplicable(reason("The slot researches nothing."))),
        };
        let mut row = b.meter(&key, who, value, whole());
        if let Some((_, _, folder)) = &s.technology {
            row = row.sub(text(folder));
        }
        if let Some(n) = &s.note {
            let _ = row.note(text(n));
        }
    }
    b.build()
}

pub struct DoctrineTrack {
    pub key: String,
    pub name: Option<String>,
    pub step: String,
    pub mastery: Option<i64>,
    pub daily: Option<String>,
    pub rewards: Vec<(String, i64)>,
}

pub fn doctrine_mastery(hour: i32, folders: &[(String, String, Vec<DoctrineTrack>)]) -> Result<Valid<MeterModel>, Refusal> {
    let mut b = MeterBuilder::new(hour, "Mastery", Format::Integer);
    b.figure(Figure::OfMax).note_label("A day").max_label("Needed for the last step");
    for (key, title, tracks) in folders {
        b.section(key, text(title));
        for t in tracks {
            let Some(name) = &t.name else {
                let none = reason("No subdoctrine is chosen on this track.");
                b.meter(&t.key, Who::named("No subdoctrine chosen"), Value::NotApplicable(none.clone()), Value::NotApplicable(none));
                continue;
            };
            let total = t.rewards.iter().map(|(_, at)| *at).max().unwrap_or(0);
            let value = t.mastery.map_or_else(|| Value::NotRecorded(reason("Doctrine mastery not recorded")), known);
            let mut row = b.meter(&t.key, Who::named(name), value, known(total)).sub(text(&t.step));
            for (label, at) in &t.rewards {
                row = row.threshold(known(*at), Some(text(label)));
            }
            if let Some(d) = &t.daily {
                let _ = row.note(text(d));
            }
        }
    }
    b.build()
}

pub struct Subjects {
    pub tag: usize,
    pub level: String,
    pub autonomy_thousandths: Option<i64>,
}

pub fn autonomy(hour: i32, rows: &[Subjects]) -> Result<Valid<MeterModel>, Refusal> {
    let mut b = MeterBuilder::new(hour, "Within Level", percent());
    b.ends().max_label("Next level");
    for r in rows {
        let value = r.autonomy_thousandths.map_or_else(|| Value::NotRecorded(reason("The subject's autonomy is not recorded at this hour")), fraction);
        b.meter(TAGS[r.tag], flag(r.tag), value, whole()).sub(text(&r.level));
    }
    b.build()
}

pub struct Cipher {
    pub owner: usize,
    pub target: usize,
    pub progress_thousandths: Option<i64>,
    pub broken: Option<String>,
}

pub fn decryption(hour: i32, pairs: &[Cipher]) -> Result<Valid<MeterModel>, Refusal> {
    let mut b = MeterBuilder::new(hour, "Progress", percent());
    b.compact().note_label("Broken");
    let groups: [(&str, &str, fn(&Cipher) -> bool); 3] = [
        ("decrypting", "Decrypting", |c| c.broken.is_none() && c.progress_thousandths.is_some()),
        ("unknown", "Not known if broken", |c| c.broken.is_none() && c.progress_thousandths.is_none()),
        ("broken", "Cipher broken", |c| c.broken.is_some()),
    ];
    for (key, title, belongs) in groups {
        let members: Vec<&Cipher> = pairs.iter().filter(|c| belongs(c)).collect();
        if members.is_empty() {
            continue;
        }
        b.section(key, text(title)).count(text(&members.len().to_string()));
        for c in members {
            let value = match (&c.broken, c.progress_thousandths) {
                (Some(_), _) => whole(),
                (None, Some(p)) => fraction(p),
                (None, None) => Value::NotRecorded(reason("Progress is not known: target strength not recorded")),
            };
            let row = b.pair(&format!("{}:{}", TAGS[c.owner], TAGS[c.target]), flag(c.owner), flag(c.target), value, whole());
            if let Some(date) = &c.broken {
                let _ = row.note(text(date));
            }
        }
    }
    b.build()
}

fn slots(hour: i32) -> Vec<ResearchSlot> {
    let p = |e: usize| 200 + wave(e, hour, 300.0) % 700;
    vec![
        ResearchSlot { technology: Some(("basic_tools".into(), "Basic Machine Tools".into(), "Industry".into())), progress_thousandths: Some(1250), note: Some("Done 3 days early".into()), unread: None },
        ResearchSlot { technology: Some(("radar".into(), "Decimetric Radar".into(), "Electronics".into())), progress_thousandths: Some(p(3)), note: Some("41 days left".into()), unread: None },
        ResearchSlot { technology: Some(("fuel".into(), "Fuel Refining".into(), "Industry".into())), progress_thousandths: Some(p(5)), note: Some("62 days left".into()), unread: None },
        ResearchSlot { technology: None, progress_thousandths: None, note: Some("14 days saved".into()), unread: None },
        ResearchSlot { technology: None, progress_thousandths: None, note: None, unread: Some("This research slot was not read at this hour.".into()) },
    ]
}

fn folders(hour: i32) -> Vec<(String, String, Vec<DoctrineTrack>)> {
    let m = |e: usize, base: f64| wave(e, hour, base);
    vec![
        ("land".into(), "Land \u{b7} Mobile Warfare".into(), vec![
            DoctrineTrack { key: "land|0".into(), name: Some("Armored Spearhead".into()), step: "Step 3 of 3 \u{b7} Modern Blitzkrieg".into(), mastery: Some(m(1, 90.0).min(200)), daily: Some("+1.5 a day".into()), rewards: vec![("Breakthrough".into(), 50), ("Blitz".into(), 100), ("Modern Blitzkrieg".into(), 200)] },
            DoctrineTrack { key: "land|1".into(), name: None, step: String::new(), mastery: None, daily: None, rewards: Vec::new() },
        ]),
        ("orbital".into(), "Orbital Warfare".into(), vec![
            DoctrineTrack { key: "orbital|0".into(), name: Some("Drop Assault".into()), step: "Step 1 of 2 \u{b7} Shock Drop".into(), mastery: None, daily: None, rewards: vec![("Shock Drop".into(), 60), ("Orbital Lance".into(), 140)] },
            DoctrineTrack { key: "orbital|1".into(), name: Some("Siege Platforms".into()), step: "Step 2 of 2 \u{b7} Lance".into(), mastery: Some(m(4, 40.0).min(140)), daily: Some("+0.8 a day".into()), rewards: vec![("Anchor".into(), 70), ("Lance".into(), 140)] },
        ]),
    ]
}

fn subjects(hour: i32) -> Vec<Subjects> {
    (0..6).map(|i| Subjects { tag: i * 3 % 20, level: if i % 2 == 0 { "Dominion".into() } else { "Puppet".into() }, autonomy_thousandths: (i != 4).then(|| wave(i, hour, 500.0) % 1000) }).collect()
}

fn ciphers(hour: i32) -> Vec<Cipher> {
    vec![
        Cipher { owner: 0, target: 5, progress_thousandths: Some(wave(2, hour, 600.0) % 1000), broken: None },
        Cipher { owner: 5, target: 7, progress_thousandths: Some(wave(7, hour, 300.0) % 1000), broken: None },
        Cipher { owner: 0, target: 7, progress_thousandths: None, broken: None },
        Cipher { owner: 1, target: 5, progress_thousandths: None, broken: Some("12 Mar 1938".into()) },
    ]
}

fn lower_bounds(hour: i32) -> Result<Valid<MeterModel>, Refusal> {
    let mut b = MeterBuilder::new(hour, "Within Level", percent());
    for (i, e) in [0usize, 2, 6].into_iter().enumerate() {
        let v = (wave(e, hour, 400.0) % 900) + 50;
        let value = if i == 1 { Value::known(Fixed::new(i128::from(v), 3).expect("fraction")) } else { Value::partial(Fixed::new(i128::from(v), 3).expect("fraction"), reason("Three days of this subject's autonomy were not read."), Bound::AtLeast) };
        b.meter(TAGS[e], flag(e), value, whole());
    }
    let partial = Value::partial(Fixed::new(410, 3).expect("fraction"), reason("One state of this subject was not read."), Bound::Partial);
    b.meter(TAGS[9], flag(9), partial, whole());
    b.build()
}

fn missing(hour: i32) -> Result<Valid<MeterModel>, Refusal> {
    let mut b = MeterBuilder::new(hour, "Within Level", percent());
    b.meter(TAGS[1], flag(1), fraction(wave(1, hour, 300.0) % 900), whole());
    b.meter(TAGS[4], flag(4), Value::NotRecorded(reason("The subject's autonomy is not recorded at this hour")), whole());
    b.meter(TAGS[8], flag(8), Value::NotApplicable(reason("The subject is no longer bound to an overlord.")), whole());
    b.meter(TAGS[11], flag(11), fraction(380), Value::NotRecorded(reason("The level's full extent is not recorded.")));
    b.build()
}

pub fn model(kind: MeterKind, hour: i32) -> Valid<MeterModel> {
    let built = match kind {
        MeterKind::Plain => autonomy(hour, &subjects(hour)),
        MeterKind::Thresholds => doctrine_mastery(hour, &folders(hour)),
        MeterKind::LowerBound => lower_bounds(hour),
        MeterKind::Missing => missing(hour),
        MeterKind::OverMax => active_research(hour, &slots(hour)),
        MeterKind::Compact => decryption(hour, &ciphers(hour)),
    };
    built.expect("scripted meters build")
}

pub fn frame(kind: MeterKind, playing: bool) -> FrameContent {
    let (title, summary, icon) = match kind {
        MeterKind::Plain => ("Autonomy", "6 subjects", widget_core::Icon::Link),
        MeterKind::Thresholds => ("Doctrine mastery", "3 tracks active", widget_core::Icon::Flask),
        MeterKind::LowerBound => ("Autonomy", "Partly read", widget_core::Icon::Link),
        MeterKind::Missing => ("Autonomy", "4 subjects", widget_core::Icon::Link),
        MeterKind::OverMax => ("Active research", "5 slots", widget_core::Icon::Flask),
        MeterKind::Compact => ("Decryption", "1 broken \u{b7} 2 decrypting \u{b7} 1 not known", widget_core::Icon::Lock),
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
    Subject { subject: "these meters".into(), things: "meters".into(), loading_label: None, pinned: true }
}

pub struct MeterLive {
    pub kind: MeterKind,
    pub panel: Panel<Meters>,
    reading: i32,
}

impl MeterLive {
    pub fn new(kind: MeterKind, size: (f32, f32)) -> Self {
        widget_frame::install();
        let mut panel = Panel::new(frame(kind, true), subject(), size);
        panel.set_body(Body::Picture);
        Self { kind, panel, reading: i32::MIN }
    }

    pub fn step(&mut self, cx: &Ctx<'_>, hour: f64, clock: &Clock, fades: Fades, playing: bool) -> (Patch, bool) {
        let k = hour.floor() as i32;
        if k != self.reading {
            self.reading = k;
            let next = (clock.interval.is_finite() && clock.interval * 60.0 >= 1.0).then(|| model(self.kind, k + 1));
            self.panel.set_model(model(self.kind, k), next);
            self.panel.set_frame(frame(self.kind, playing));
        }
        let rebuilt = self.panel.rebuild(cx, fades);
        self.panel.pose(cx, clock);
        (self.panel.patch(), rebuilt)
    }
}

pub fn single(kind: MeterKind, hour: i32, size: (f32, f32), mode: Mode, scale: f32, text: &TextSystem) -> Patch {
    let s = Scale::new(scale).expect("scale");
    let tokens = Tokens::resolve(Theme::built_in(mode), s);
    let styles = FamilyStyles::at(s);
    let cx = Ctx::new(&tokens, &styles, text, crate::ctx_revision(mode, scale)).with_art(&Flags);
    let mut live = MeterLive::new(kind, size);
    live.step(&cx, f64::from(hour), &Clock::still(0.0), Fades::NONE, false).0
}

pub struct MeterPage {
    pub cfg: PageConfig,
    pub tokens: Tokens,
    pub styles: FamilyStyles,
    pub widgets: Vec<(Placement, MeterLive)>,
    pub hour: f64,
}

impl MeterPage {
    pub fn new(cfg: PageConfig) -> Self {
        let scale = Scale::new(cfg.scale).expect("positive scale");
        let tokens = Tokens::resolve(Theme::built_in(cfg.mode), scale);
        let styles = FamilyStyles::at(scale);
        let cols = 3usize;
        let rows = METERS.len().div_ceil(cols);
        let (pw, ph) = (cfg.size.0 as f32, cfg.size.1 as f32);
        let gap = (styles.frame.body_pad_x * cfg.scale).round();
        let cw = ((pw - gap * (cols as f32 + 1.0)) / cols as f32).floor();
        let rh = ((ph - gap * (rows as f32 + 1.0)) / rows as f32).floor();
        let widgets = METERS
            .iter()
            .enumerate()
            .map(|(i, &kind)| {
                let (c, r) = ((i % cols) as f32, (i / cols) as f32);
                let (x, y) = ((gap + c * (cw + gap)).round(), (gap + r * (rh + gap)).round());
                (Placement { rect: Rect::new(x, y, x + cw, y + rh), layer: Layer::Page }, MeterLive::new(kind, (cw, rh)))
            })
            .collect();
        MeterPage { cfg, tokens, styles, widgets, hour: f64::from(JAN_1936 + 2000) }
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

impl crate::Page for MeterPage {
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
        MeterPage::step(self, dt, text, out)
    }
}

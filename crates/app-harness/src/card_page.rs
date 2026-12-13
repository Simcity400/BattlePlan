use scene_marks::{ArtId, Fades, Patch, RampId, Rect};
use scene_render::{Layer, Placement};
use scene_style::{FamilyStyles, Mode, RampKind, Scale, Theme, Tokens};
use scene_text::TextSystem;
use widget_card::{ArtShape, Card, CardBuilder, CardModel, StateMark};
use widget_core::body::Subject;
use widget_core::model::{Refusal, Valid};
use widget_core::value::{Bound, Reason};
use widget_core::{Art, Body, Clock, Ctx, Fixed, Format, FrameContent, NumberFormat, Panel, Percent, Text, TextValue, TimeChip, Value};
use widget_card::meter::Who;

use crate::Look;
use crate::family_page::{Flags, JAN_1936, NAMES, TAGS, look, wave};
use crate::page::{PageConfig, StepStats};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardKind {
    Heroes,
    Sections,
    MissingHero,
    LongText,
    Narrow,
}

pub const CARDS: [CardKind; 5] = [CardKind::Heroes, CardKind::Sections, CardKind::MissingHero, CardKind::LongText, CardKind::Narrow];

const DAY: i32 = 24;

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

fn percent() -> Format {
    Format::Number(NumberFormat::new(0).percent(Percent::Fraction))
}

fn flag(e: usize) -> Art {
    Art::new(format!("flag:{e}"), TAGS[e])
}

pub struct Glance {
    pub country: usize,
    pub divisions: (Value, Value),
    pub manpower: (Value, Value),
    pub factories: (Value, Value),
    pub readiness: Vec<(&'static str, Value)>,
}

pub fn at_a_glance(hour: i32, g: &Glance) -> Result<Valid<CardModel>, Refusal> {
    let mut b = CardBuilder::new(hour, "Level", percent());
    b.flag(flag(g.country));
    b.hero("divisions", "Divisions", Format::Integer, g.divisions.0.clone()).change(g.divisions.1.clone());
    b.hero("manpower", "Manpower", Format::Integer, g.manpower.0.clone()).change(g.manpower.1.clone());
    b.hero("factories", "Military factories", Format::Integer, g.factories.0.clone()).change(g.factories.1.clone());
    b.section("readiness", text("Readiness"));
    for (name, v) in &g.readiness {
        b.meter(&format!("readiness:{name}"), None, Who::named(name), v.clone(), known(1));
    }
    b.build()
}

pub struct Leader {
    pub name: Option<String>,
    pub country: usize,
    pub rank: String,
    pub skill: Option<(i64, i64)>,
    pub won: i64,
    pub lost: i64,
    pub battles_partial: bool,
    pub experience: Option<i64>,
    pub next_level: Option<i64>,
    pub traits: Option<Vec<String>>,
    pub training: Vec<(String, Option<i64>, i64)>,
}

pub fn dossier(hour: i32, l: &Leader) -> Result<Valid<CardModel>, Refusal> {
    let mut b = CardBuilder::new(hour, "Experience", Format::Integer);
    b.art_shape(ArtShape::Portrait).meter_max_label("Needed");
    let name = l.name.as_deref().map_or_else(|| TextValue::NotRecorded(reason("The name was not recorded")), text);
    let skill = l.skill.map_or_else(|| "skill not recorded".to_owned(), |(s, m)| format!("\u{2605} {s} / {m}"));
    let partial = reason("Battle counts are incomplete: some battles were not recorded.");
    let record = format!("{} won \u{b7} {} lost", l.won, l.lost);
    let battles = if l.battles_partial { TextValue::Partial { text: Text::new(record).expect("record"), reason: partial.clone(), bound: Bound::Partial } } else { text(&record) };
    b.item("leader", name).art(Art::new("portrait:leader", "GEN")).sub(text(&format!("{} \u{b7} {skill}", l.rank))).sub_flag(flag(l.country)).figure("Battles", battles);
    b.section("record", text("Record"));
    if l.battles_partial {
        b.list("record:battles", Some(text("Battles")), Vec::new(), TextValue::NotRecorded(partial));
    } else if l.won + l.lost == 0 {
        b.list("record:battles", Some(text("Battles")), Vec::new(), text("No battles yet"));
    } else {
        b.meter("record:battles", Some(text("Won")), Who::named("Of decided battles"), known(l.won), known(l.won + l.lost));
    }
    b.section("growth", text("Growth"));
    let xp = l.experience.map_or_else(|| Value::NotRecorded(reason("Experience was not recorded at this date")), known);
    let next = l.next_level.map_or_else(|| Value::NotRecorded(reason("The experience needed for the next skill level is not recorded")), known);
    b.meter("experience", Some(text("XP")), Who::named("Next skill level"), xp, next);
    match &l.traits {
        Some(t) => b.list("traits", Some(text("Traits")), t.iter().map(|s| text(s)).collect(), text("No traits")),
        None => b.list("traits", Some(text("Traits")), Vec::new(), TextValue::NotRecorded(reason("Traits were not recorded at this date"))),
    };
    for (k, (trait_name, have, need)) in l.training.iter().enumerate() {
        let value = have.map_or_else(|| Value::NotRecorded(reason("Training experience was not recorded")), known);
        b.meter(&format!("training:{k}"), (k == 0).then(|| text("Training")), Who::named(trait_name), value, known(*need));
    }
    b.build()
}

pub struct Goal {
    pub key: String,
    pub kind: Option<String>,
    pub target: usize,
    pub place: String,
    pub progress: Option<Option<i64>>,
    pub figure: (String, Option<String>),
    pub state: Option<(StateMark, String)>,
}

pub fn war_goals(hour: i32, goals: &[Goal]) -> Result<Valid<CardModel>, Refusal> {
    let mut b = CardBuilder::new(hour, "Justified", percent());
    b.strong_titles();
    for g in goals {
        let kind = g.kind.as_deref().map_or_else(|| TextValue::NotRecorded(reason("The kind of war goal was not recorded")), text);
        let mut row = b.item(&g.key, kind).flag(flag(g.target)).place(text(&g.place));
        if let Some(p) = g.progress {
            row = row.meter(p.map_or_else(|| Value::NotRecorded(reason("Justification progress was not recorded")), fraction), known(1));
        }
        let (label, value) = &g.figure;
        row = row.figure(label, value.as_deref().map_or_else(|| TextValue::NotRecorded(reason("The war goal's expiry was not recorded")), text));
        if let Some((mark, words)) = &g.state {
            let _ = row.state(*mark, text(words));
        }
    }
    b.build()
}

pub struct Spirit {
    pub key: String,
    pub name: Option<String>,
    pub since: String,
}

pub fn national_spirits(hour: i32, held: &[Spirit]) -> Result<Valid<CardModel>, Refusal> {
    let mut b = CardBuilder::new(hour, "Progress", percent());
    b.art_shape(ArtShape::Icon);
    b.section("held", text("National spirits")).tally(text(&held.len().to_string()));
    for s in held {
        let name = s.name.as_deref().map_or_else(|| TextValue::NotRecorded(reason("The spirit's name was not recorded")), text);
        let short: String = s.name.as_deref().unwrap_or("?").chars().take(2).collect();
        b.item(&s.key, name).art(Art::new(format!("idea:{}", s.key), short)).figure("Since", text(&s.since));
    }
    b.build()
}

pub struct Focus {
    pub name: String,
    pub day: i64,
    pub of: i64,
    pub permyriad: Option<i64>,
    pub days_left: Option<i64>,
    pub completed: Vec<(String, Option<i32>)>,
}

pub fn national_focus(hour: i32, f: &Focus) -> Result<Valid<CardModel>, Refusal> {
    let mut b = CardBuilder::new(hour, "Progress", Format::Number(NumberFormat::new(2).percent(Percent::Fraction)));
    b.art_shape(ArtShape::Square);
    let progress = f.permyriad.map_or_else(|| Value::NotRecorded(reason("Progress was not recorded")), |p| Value::known(Fixed::new(i128::from(p), 4).expect("progress")));
    let left = f.days_left.map_or_else(|| TextValue::NotRecorded(reason("Days left were not recorded")), |d| text(&format!("{d} days left")));
    b.item("current", text(&f.name)).art(Art::new("focus:current", "FO")).sub(text(&format!("Day {} of {}", f.day, f.of))).meter(progress, known(1)).figure("Days left", left).state(StateMark::Running, text("In progress"));
    let undated = f.completed.iter().filter(|(_, d)| d.is_none()).count();
    for (k, (name, date)) in f.completed.iter().enumerate() {
        if date.is_none() && k == f.completed.len() - undated {
            b.section("undated", text(widget_core::missing::DASH)).tally(text(&undated.to_string()));
        }
        let row = b.item(&format!("done:{k}"), text(name)).art(Art::new(format!("focus:{k}"), "FO"));
        let _ = match date {
            Some(h) => row.date(*h),
            None => row.date_not_recorded(reason("Already complete when first read")),
        };
    }
    b.build()
}

fn glance(hour: i32, missing: bool) -> Glance {
    let w = |e: usize, base: f64| wave(e, hour, base);
    let earlier = hour - 30 * DAY;
    let then = |e: usize, base: f64| wave(e, earlier, base);
    let partial = |v: i64| Value::partial(Fixed::integer(i128::from(v)), reason("Two weeks of this figure were not read."), Bound::Partial);
    if missing {
        return Glance {
            country: 4,
            divisions: (Value::NotRecorded(reason("Divisions were not recorded at this hour")), known(then(1, 80.0))),
            manpower: (known(w(2, 900_000.0)), partial(then(2, 900_000.0))),
            factories: (known(w(3, 60.0)), Value::NotRecorded(reason("Factories were not recorded 30 days ago"))),
            readiness: vec![("War support", Value::NotRecorded(reason("War support was not recorded at this hour"))), ("Stability", fraction(w(5, 400.0) % 1000))],
        };
    }
    Glance {
        country: 0,
        divisions: (known(w(1, 80.0)), known(then(1, 80.0))),
        manpower: (known(w(2, 900_000.0)), known(then(2, 900_000.0))),
        factories: (known(w(3, 60.0)), known(w(3, 60.0))),
        readiness: vec![
            ("War support", fraction(w(4, 500.0) % 1000)),
            ("Stability", fraction(w(5, 400.0) % 1000)),
            ("Equipment fill", Value::partial(Fixed::new(i128::from(w(6, 300.0) % 1000), 3).expect("fill"), reason("Two stockpiles were not read."), Bound::AtLeast)),
        ],
    }
}

fn leader(hour: i32) -> Leader {
    Leader {
        name: Some("Ottavio Brennar".into()),
        country: 2,
        rank: "Field marshal".into(),
        skill: Some((5, 7)),
        won: 14,
        lost: 5,
        battles_partial: false,
        experience: Some(wave(1, hour, 120.0) % 250),
        next_level: Some(250),
        traits: Some(vec!["Brilliant Strategist \u{b7} 1939".into(), "Trickster \u{b7} before 1936".into(), "Infantry Officer \u{b7} 1938".into()]),
        training: vec![("Armor Officer".into(), Some(wave(2, hour, 40.0) % 100), 100), ("Commando".into(), None, 150)],
    }
}

fn long_spirits() -> Vec<Spirit> {
    vec![
        Spirit { key: "ministry".into(), name: Some("Ministry of Armaments and War Production of the United Provinces".into()), since: "Since 12 March 1938, held through three governments".into() },
        Spirit { key: "union".into(), name: Some("\u{421}\u{43e}\u{44e}\u{437} \u{420}\u{435}\u{441}\u{43f}\u{443}\u{431}\u{43b}\u{438}\u{43a} \u{2014} \u{43f}\u{44f}\u{442}\u{438}\u{43b}\u{435}\u{442}\u{43d}\u{438}\u{439} \u{43f}\u{43b}\u{430}\u{43d} \u{432}\u{43e}\u{441}\u{441}\u{442}\u{430}\u{43d}\u{43e}\u{432}\u{43b}\u{435}\u{43d}\u{438}\u{44f}".into()), since: "Since 1 Jan 1936".into() },
        Spirit { key: "greek".into(), name: Some("\u{395}\u{3bb}\u{3bb}\u{3b7}\u{3bd}\u{3b9}\u{3ba}\u{3ae} \u{394}\u{3b7}\u{3bc}\u{3bf}\u{3ba}\u{3c1}\u{3b1}\u{3c4}\u{3af}\u{3b1} \u{3ba}\u{3b1}\u{3b9} \u{3bf} \u{3bc}\u{3b1}\u{3ba}\u{3c1}\u{3cd}\u{3c2} \u{3b4}\u{3c1}\u{3cc}\u{3bc}\u{3bf}\u{3c2}".into()), since: "Since 3 Jun 1937".into() },
        Spirit { key: "unnamed".into(), name: None, since: "Since 9 Sep 1939".into() },
        Spirit { key: "short".into(), name: Some("Neutrality".into()), since: "Since 1 Jan 1936".into() },
    ]
}

fn goals() -> Vec<Goal> {
    vec![
        Goal { key: "justify:11".into(), kind: Some("Take state".into()), target: 1, place: "Invented state 1".into(), progress: Some(Some(640)), figure: ("Days left".into(), Some("21 days left".into())), state: Some((StateMark::Running, "Justifying".into())) },
        Goal { key: "goal:1".into(), kind: Some("Puppet".into()), target: 2, place: "Invented state 2 \u{b7} Invented state 3".into(), progress: None, figure: ("Expiry".into(), Some("Expires 3 Mar 1940".into())), state: Some((StateMark::Running, "At war".into())) },
        Goal { key: "goal:2".into(), kind: Some("Conquer".into()), target: 3, place: "Invented state 4".into(), progress: None, figure: ("Expiry".into(), None), state: Some((StateMark::Waiting, "Ready".into())) },
        Goal { key: "goal:3".into(), kind: Some("Conquer".into()), target: 6, place: "Invented state 5".into(), progress: None, figure: ("Expired".into(), Some("3 Mar 1939".into())), state: Some((StateMark::Ended, "Expired".into())) },
        Goal { key: "unread".into(), kind: None, target: 8, place: "Invented state 6".into(), progress: Some(None), figure: ("Days left".into(), None), state: None },
    ]
}

pub fn model(kind: CardKind, hour: i32) -> Valid<CardModel> {
    let built = match kind {
        CardKind::Heroes => at_a_glance(hour, &glance(hour, false)),
        CardKind::Sections => dossier(hour, &leader(hour)),
        CardKind::MissingHero => at_a_glance(hour, &glance(hour, true)),
        CardKind::LongText => national_spirits(hour, &long_spirits()),
        CardKind::Narrow => war_goals(hour, &goals()),
    };
    built.expect("scripted cards build")
}

pub fn focus_view(hour: i32) -> Valid<CardModel> {
    let f = Focus { name: "Armament Rationalization".into(), day: 32, of: 70, permyriad: Some(4571), days_left: Some(38), completed: vec![("Fall Gelb".into(), Some(hour - 30 * DAY)), ("Four Year Plan".into(), None)] };
    national_focus(hour, &f).expect("the focus card builds")
}

pub fn size(kind: CardKind) -> (f32, f32) {
    match kind {
        CardKind::Narrow => (360.0, 300.0),
        _ => (480.0, 300.0),
    }
}

pub fn frame(kind: CardKind, playing: bool) -> FrameContent {
    let (title, summary, icon) = match kind {
        CardKind::Heroes => (format!("{} at a glance", NAMES[0]), "Followed country", widget_core::Icon::Grid),
        CardKind::Sections => ("General career".to_owned(), "Dossier", widget_core::Icon::History),
        CardKind::MissingHero => (format!("{} at a glance", NAMES[4]), "Partly recorded", widget_core::Icon::Grid),
        CardKind::LongText => ("National spirits".to_owned(), "5 held", widget_core::Icon::Star),
        CardKind::Narrow => ("War goals".to_owned(), "5 goals", widget_core::Icon::Handshake),
    };
    FrameContent {
        icon: Some(icon.art()),
        title: title.into(),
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
    Subject { subject: "this card".into(), things: "rows".into(), loading_label: None, pinned: true }
}

pub struct CardLive {
    pub kind: CardKind,
    pub panel: Panel<Card>,
    reading: i32,
}

impl CardLive {
    pub fn new(kind: CardKind, size: (f32, f32)) -> Self {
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

pub fn single(kind: CardKind, hour: i32, size: (f32, f32), mode: Mode, scale: f32, text: &TextSystem) -> Patch {
    let s = Scale::new(scale).expect("scale");
    let tokens = Tokens::resolve(Theme::built_in(mode), s);
    let styles = FamilyStyles::at(s);
    let cx = Ctx::new(&tokens, &styles, text, crate::ctx_revision(mode, scale)).with_art(&Flags);
    let mut live = CardLive::new(kind, size);
    live.step(&cx, f64::from(hour), &Clock::still(0.0), Fades::NONE, false).0
}

pub struct CardPage {
    pub cfg: PageConfig,
    pub tokens: Tokens,
    pub styles: FamilyStyles,
    pub widgets: Vec<(Placement, CardLive)>,
    pub hour: f64,
}

impl CardPage {
    pub fn new(cfg: PageConfig) -> Self {
        let scale = Scale::new(cfg.scale).expect("positive scale");
        let tokens = Tokens::resolve(Theme::built_in(cfg.mode), scale);
        let styles = FamilyStyles::at(scale);
        let cols = 3usize;
        let rows = CARDS.len().div_ceil(cols);
        let (pw, ph) = (cfg.size.0 as f32, cfg.size.1 as f32);
        let gap = (styles.frame.body_pad_x * cfg.scale).round();
        let cw = ((pw - gap * (cols as f32 + 1.0)) / cols as f32).floor();
        let rh = ((ph - gap * (rows as f32 + 1.0)) / rows as f32).floor();
        let widgets = CARDS
            .iter()
            .enumerate()
            .map(|(i, &kind)| {
                let (c, r) = ((i % cols) as f32, (i / cols) as f32);
                let (x, y) = ((gap + c * (cw + gap)).round(), (gap + r * (rh + gap)).round());
                (Placement { rect: Rect::new(x, y, x + cw, y + rh), layer: Layer::Page }, CardLive::new(kind, (cw, rh)))
            })
            .collect();
        CardPage { cfg, tokens, styles, widgets, hour: f64::from(JAN_1936 + 2000) }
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

impl crate::Page for CardPage {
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
        CardPage::step(self, dt, text, out)
    }
}

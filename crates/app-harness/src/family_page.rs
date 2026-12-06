use std::sync::Arc;

use widget_core::model::Valid;
use scene_marks::{ArtId, Fades, Patch, Point, Rect, RampId, Scene};
use scene_render::{BackdropSpec, GlassTier, Layer, Placement};
use scene_style::{FamilyStyles, Mode, RampKind, Scale, Theme, Tokens};
use scene_text::TextSystem;
use widget_bars::{AxisChoice, Bars, BarsBuilder, BarsModel, PartSpec, Readout, Who};
use widget_core::body::{Choice, EmptyReason, Failure, LoadingLabel, Refusal, Retry, Span, Subject};
use widget_core::model::Paint;
use widget_core::value::{Direction, Reason};
use widget_core::{Art, ArtAtlas, Body, Clock, CountryChip, Ctx, Fixed, Format, FrameContent, NumberFormat, Panel, TextValue, TimeChip, Value, ViewSwitch};
use widget_time_chart::TimeChart;

pub use crate::family_charts::{CAMPAIGN_END, CHARTS, Chart, Feed};
use crate::Look;
use crate::table_page::{TABLES, TableLive};
use crate::page::{PageConfig, StepStats, flag_pixels, text_gamma};

pub const NAMES: [&str; 20] = [
    "Arvenia", "Belmar", "Cordia", "Dravia", "Estrel", "Falkmark", "Galdor", "Hesperine", "Ilvany", "Jessmar", "Kesprais Union", "Lorvane",
    "Morvaine", "Nostra", "Oskaria", "Pellar", "Quessa", "Союз Республик", "Ελληνική Δημοκρατία", "大和帝國",
];

pub const TAGS: [&str; 20] = ["ARV", "BEL", "COR", "DRA", "EST", "FAL", "GAL", "HES", "ILV", "JES", "KES", "LOR", "MOR", "NOS", "OSK", "PEL", "QUE", "SRS", "ELD", "YAM"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Race,
    Need,
    Shares,
    Stacked,
    Butterfly,
    Opponents,
    Net,
    Pair,
    Gap,
    Waiting,
    State(StateKind),
    Chart(Chart),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateKind {
    Loading,
    Outside,
    NotRecorded,
    NotApplicable,
    Refused,
    Failed,
    Empty,
    Choose,
}

pub const FORMS: [Kind; 9] = [Kind::Race, Kind::Need, Kind::Shares, Kind::Stacked, Kind::Butterfly, Kind::Opponents, Kind::Net, Kind::Pair, Kind::Gap];
pub const STATES: [StateKind; 8] =
    [StateKind::Loading, StateKind::Outside, StateKind::NotRecorded, StateKind::NotApplicable, StateKind::Refused, StateKind::Failed, StateKind::Empty, StateKind::Choose];

pub const JAN_1936: i32 = 60_759_360;

pub const GAP: (i32, i32) = (JAN_1936 + 2600, JAN_1936 + 2900);

pub const FLAG_BASE: u32 = 1000;

pub(crate) fn wave(e: usize, hour: i32, base: f64) -> i64 {
    let h = f64::from(hour - JAN_1936);
    let s = e as f64 * 1.37;
    let w = 1.0 + 0.30 * (h * (0.0011 + 0.0004 * (s % 1.0)) + s).sin() + 0.12 * (h * 0.0071 + s * 2.1).sin();
    (base * (1.0 + 0.4 * (s % 1.3)) * w * (1.0 + h / 40_000.0)).round() as i64
}

fn known(v: i64) -> Value {
    Value::known(Fixed::integer(i128::from(v)))
}

fn text(t: &str) -> TextValue {
    TextValue::from_option(Some(t), reason("no text"))
}

fn reason(r: &str) -> Reason {
    Reason::new(r).expect("reason")
}

fn who(e: usize) -> Who {
    Who::named(NAMES[e], Paint::Series((e % 20) as u8)).art(Art::new(format!("flag:{e}"), TAGS[e]))
}

pub fn model(kind: Kind, hour: i32) -> Option<Valid<BarsModel>> {
    let model = match kind {
        Kind::Race | Kind::Waiting | Kind::Gap => {
            let mut b = BarsBuilder::race(hour, "Divisions", Format::Integer);
            b.unit("Divisions").ranked().top(12).follow("ARV");
            for e in 0..16 {
                if e == 5 && ((hour - JAN_1936) / 600) % 2 == 1 {
                    continue;
                }
                b.row(TAGS[e], who(e), known(wave(e, hour, 120.0)));
            }
            b.sorted(Direction::Descending);
            b.build()
        }
        Kind::Need => {
            let mut b = BarsBuilder::race(hour, "Fuel a day", Format::Integer);
            b.axis(AxisChoice::Off);
            for (i, branch) in ["Army", "Navy", "Air force"].into_iter().enumerate() {
                let have = wave(i + 3, hour, 30.0);
                let need = wave(i + 7, hour, 34.0);
                let short = (need - have).max(0);
                let readout = Readout {
                    primary: text(&format!("{have} / {need} a day")),
                    note: None,
                    shortfall: (short > 0).then(|| text(&format!("\u{2212}{short}"))),
                };
                b.row(branch, Who::named(branch, Paint::Series((i + 3) as u8)), known(have)).target(known(need)).readout(readout);
            }
            b.build()
        }
        Kind::Shares | Kind::Stacked => {
            let parts = [PartSpec::new("axis", "Axis", Paint::Series(5)), PartSpec::new("allies", "Allies", Paint::Series(0)), PartSpec::new("comintern", "Comintern", Paint::Series(2))];
            let mut b = if kind == Kind::Shares {
                BarsBuilder::shares(hour, "Air wings", Format::Integer, &parts)
            } else {
                BarsBuilder::stacked(hour, "Divisions", Format::Integer, &parts)
            };
            let regions = if kind == Kind::Shares { ["Northern Reach", "Ostmark Gulf", "Lorvane Coast", "Pellar Basin", "Kesprais Sea"] } else { ["Front", "Reserve", "Garrison", "", ""] };
            for (i, region) in regions.into_iter().filter(|r| !r.is_empty()).enumerate() {
                let p: Vec<i64> = (0..3).map(|k| wave(i * 3 + k, hour, 30.0)).collect();
                let whole = if kind == Kind::Shares && i == 3 { Value::NotRecorded(reason("Air region unread")) } else { known(p.iter().sum()) };
                let row = b.share_row(&format!("r{i}"), Who::named(region, Paint::Series(0)), whole, ["axis", "allies", "comintern"].into_iter().zip(&p).map(|(k, v)| (Arc::from(k), known(*v))));
                if kind == Kind::Shares {
                    row.readout(Readout::of(text(&format!("{} air wings", p.iter().sum::<i64>()))));
                }
            }
            b.build()
        }
        Kind::Butterfly => {
            let mut b = BarsBuilder::butterfly(hour, "Industry received", "Industry sent", Format::Integer);
            for e in 0..7 {
                b.sides_row(TAGS[e], who(e), known(wave(e, hour, 40.0)), if e == 4 { Value::Zero } else { known(wave(e + 9, hour, 30.0)) });
            }
            b.build()
        }
        Kind::Opponents => {
            let mut b = BarsBuilder::opponents(hour, "Casualties", Format::Integer);
            for i in 0..6 {
                let (l, r) = (i, i + 8);
                b.pair_row(&format!("{}-{}", TAGS[l], TAGS[r]), Some((who(l), known(wave(l, hour, 900.0)))), Some((TAGS[r], who(r), known(wave(r, hour, 800.0)))));
            }
            b.build()
        }
        Kind::Net => {
            let mut b = BarsBuilder::net(hour, "Net a day", Format::Number(NumberFormat::new(0).signed()), ("In", "Out"), Format::Integer);
            for (i, res) in ["Oil", "Steel", "Rubber", "Chromium", "Tungsten"].into_iter().enumerate() {
                if i == 4 {
                    b.row(res, Who::named(res, Paint::Series(9)), Value::NotApplicable(reason("This mod has no tungsten")));
                    continue;
                }
                let (inflow, outflow) = (wave(i, hour, 20.0), wave(i + 5, hour, 20.0));
                let net = inflow - outflow;
                let caption = if net < 0 { "Short a day" } else if net > 0 { "Surplus a day" } else { "Balanced" };
                b.row(res, Who::named(res, Paint::Series((i * 4 % 20) as u8)), known(net)).in_out(known(inflow), known(outflow)).caption(text(caption));
            }
            b.build()
        }
        Kind::Pair => {
            let mut b = BarsBuilder::stacked_pair(hour, "Kills", "Losses", Format::Integer);
            for e in 0..6 {
                b.sides_row(TAGS[e], who(e), known(wave(e + 2, hour, 50.0)), known(wave(e, hour, 70.0)));
            }
            b.build()
        }
        Kind::State(_) | Kind::Chart(_) => return None,
    };
    Some(model.expect("scripted models build"))
}

pub fn frame(kind: Kind, hour: i32, playing: bool) -> FrameContent {
    let (title, summary, icon) = match kind {
        Kind::Race => ("Army Size", "", widget_core::Icon::Shield),
        Kind::Need => ("Fuel by branch", "Against need", widget_core::Icon::Droplet),
        Kind::Shares => ("Air superiority by region", "Share of air wings", widget_core::Icon::Plane),
        Kind::Stacked => ("Supply", "Share of divisions", widget_core::Icon::Shield),
        Kind::Butterfly => ("Lend-lease balance", "Industry", widget_core::Icon::ChartBars),
        Kind::Opponents => ("Casualties between countries", "Both sides", widget_core::Icon::Target),
        Kind::Net => ("Resource balance", "Net a day", widget_core::Icon::Layers),
        Kind::Pair => ("Air kills & losses", "Planes", widget_core::Icon::Target),
        Kind::Gap => ("Naval losses", "Ships", widget_core::Icon::Shield),
        Kind::Waiting => ("Army size", "Reading", widget_core::Icon::Shield),
        Kind::Chart(c) => {
            let (t, s) = c.title();
            (t, s, widget_core::Icon::ChartLine)
        }
        Kind::State(s) => match s {
            StateKind::Loading => ("Naval losses", "", widget_core::Icon::Shield),
            StateKind::Outside => ("Factories", "", widget_core::Icon::Factory),
            StateKind::NotRecorded => ("Spy networks", "", widget_core::Icon::Eye),
            StateKind::NotApplicable => ("Navy size", "", widget_core::Icon::Flows),
            StateKind::Refused => ("Convoy routes", "", widget_core::Icon::Anchor),
            StateKind::Failed => ("Army losses", "", widget_core::Icon::ChartLine),
            StateKind::Empty => ("Land battles", "", widget_core::Icon::Swords),
            StateKind::Choose => ("Division templates", "", widget_core::Icon::Grid),
        },
    };
    let time = match kind {
        Kind::Chart(Chart::Campaign) => TimeChip::Campaign,
        Kind::Gap if (GAP.0..GAP.1).contains(&hour) => TimeChip::Held { hour: GAP.0 - 1 },
        Kind::Waiting => TimeChip::Reading { hour, spinner: true },
        _ => TimeChip::Live { playing },
    };
    FrameContent {
        title: title.into(),
        icon: Some(icon.art()),
        summary: (!summary.is_empty()).then(|| summary.into()),
        country: match kind {
            Kind::Race | Kind::Need => Some(CountryChip { label: NAMES[0].into(), art: Some(Art::new("flag:0", TAGS[0])), count: None }),
            Kind::Chart(c) if c.countries() => Some(CountryChip { label: format!("{} Countries", c.lines()), art: Some(widget_core::Icon::Globe.art()), count: u32::try_from(c.lines()).ok() }),
            _ => None,
        },
        views: (kind == Kind::Race).then(|| ViewSwitch { icon: widget_core::Icon::ChartBars, label: format!("{title} view"), choices: vec!["Race".into(), "Mix".into()], current: 0 }),
        time: Some(time),
        editing: false,
        measure: match kind {
            Kind::Race => Some("Divisions".into()),
            Kind::Chart(c) if c.countries() => Some("Available".into()),
            _ => None,
        },
        busy: false,
        window: None,
        back: None,
    }
}

pub fn body(kind: Kind, hour: i32) -> Body {
    match kind {
        Kind::Gap if (GAP.0..GAP.1).contains(&hour) => Body::Held { since: GAP.0 - 1 },
        Kind::Waiting => Body::Waiting,
        Kind::State(s) => match s {
            StateKind::Loading => Body::Loading { label: LoadingLabel::Loading, label_shown: true },
            StateKind::Outside => Body::OutsideRecording { covers: Some(Span { first: JAN_1936, last: JAN_1936 + 24 * 365 * 9 }) },
            StateKind::NotRecorded => Body::NotRecorded { reason: Some("spy network table absent".into()), span: Some(Span { first: JAN_1936 + 24 * 365 * 5, last: JAN_1936 + 24 * 365 * 9 }) },
            StateKind::NotApplicable => Body::NotApplicable { reason: "Estrel has no navy at this time.".into() },
            StateKind::Refused => Body::Refused {
                refusal: Refusal { subject: Some("convoy routes".into()), cause: None, reason: "Routes are drawn only for seas this mod keeps.".into(), detail: "sea zone table v3".into() },
            },
            StateKind::Failed => Body::Failed { failure: Failure { reason: Some("The recording stopped answering.".into()), detail: "pipe closed".into() }, retry: Retry::Stream },
            StateKind::Empty => Body::Empty { reason: EmptyReason::Nothing { message: None, partial: true } },
            StateKind::Choose => Body::Choose { choice: Choice::Country { prompt: None } },
        },
        _ => Body::Picture,
    }
}

pub fn subject(kind: Kind) -> Subject {
    let (subject, things) = match kind {
        Kind::State(StateKind::Loading) => ("naval losses", "battles"),
        Kind::State(StateKind::Failed) => ("army losses", "battles"),
        Kind::State(StateKind::Empty) => ("land battles", "battles"),
        Kind::State(StateKind::Choose) => ("division templates", "templates"),
        Kind::State(StateKind::Outside) => ("factories", "factories"),
        _ => ("this widget", "rows"),
    };
    Subject { subject: subject.into(), things: things.into(), loading_label: None, pinned: true }
}

pub struct Flags;

impl ArtAtlas for Flags {
    fn sprite(&self, handle: &str, _: scene_marks::ArtSize) -> Option<ArtId> {
        handle.strip_prefix("flag:").and_then(|i| i.parse::<u32>().ok()).map(|i| ArtId(i + FLAG_BASE))
    }
}

pub enum Panels {
    Bars(Box<Panel<Bars>>),
    Chart(Box<Panel<TimeChart>>, Box<Feed>),
}

pub struct Live {
    pub kind: Kind,
    pub panel: Panels,
    reading: i32,
    zoomed: bool,
}

impl Live {
    pub fn new(kind: Kind, size: (f32, f32)) -> Self {
        let panel = match kind {
            Kind::Chart(c) => Panels::Chart(Box::new(Panel::new(frame(kind, 0, true), subject(kind), size)), Box::new(Feed::new(c))),
            _ => Panels::Bars(Box::new(Panel::new(frame(kind, 0, true), subject(kind), size))),
        };
        Self { kind, panel, reading: i32::MIN, zoomed: false }
    }

    pub fn scene(&self) -> &Scene {
        match &self.panel {
            Panels::Bars(p) => p.scene(),
            Panels::Chart(p, _) => p.scene(),
        }
    }

    pub fn family(&self) -> crate::page::Family {
        if matches!(self.kind, Kind::Chart(_)) { crate::page::Family::Chart } else { crate::page::Family::Bars }
    }

    pub fn step(&mut self, cx: &Ctx<'_>, hour: f64, clock: &Clock, fades: Fades, playing: bool) -> (Patch, bool) {
        let k = hour.floor() as i32;
        let slow = clock.interval.is_finite() && clock.interval * 60.0 >= 1.0;
        match &mut self.panel {
            Panels::Bars(panel) => {
                if k != self.reading {
                    self.reading = k;
                    let held = matches!(self.kind, Kind::Gap) && (GAP.0..GAP.1).contains(&k);
                    let at = if held { GAP.0 - 1 } else { k };
                    if let Some(now) = model(self.kind, at) {
                        let next = (!held && slow).then(|| model(self.kind, at + 1)).flatten();
                        panel.set_model(now, next);
                    }
                    panel.set_body(body(self.kind, k));
                    panel.set_frame(frame(self.kind, k, playing));
                }
                let rebuilt = panel.rebuild(cx, fades);
                let held = matches!(panel.body(), Body::Held { .. });
                let clock = Clock { fraction: if held { 0.0 } else { clock.fraction }, ..*clock };
                panel.pose(cx, &clock);
                (panel.patch(), rebuilt)
            }
            Panels::Chart(panel, feed) => {
                if k != self.reading {
                    self.reading = k;
                    let whole = feed.chart == Chart::Campaign;
                    let now = feed.at(if whole { CAMPAIGN_END } else { k }).clone();
                    let next = (slow && !whole).then(|| feed.chart.step(&now, k + 1));
                    panel.set_model(now, next);
                    panel.set_playback(whole.then_some(k));
                    panel.set_body(Body::Picture);
                    panel.set_frame(frame(self.kind, k, playing));
                }
                let mut rebuilt = panel.rebuild(cx, fades);
                if feed.chart == Chart::Zoom && !self.zoomed
                    && let Some(b) = panel.body_rect()
                {
                    self.zoomed = true;
                    let at = Point::new(b.x0 + b.width() * 0.4, b.centre().y);
                    for _ in 0..6 {
                        panel.wheel(cx, at, Point::new(0.0, -1.0));
                    }
                    rebuilt |= panel.rebuild(cx, fades);
                }
                if feed.chart == Chart::Parts && !self.zoomed
                    && let Some(b) = panel.body_rect()
                {
                    self.zoomed = true;
                    panel.pointer_move(cx, Point::new(b.x0 + b.width() * 0.62, b.y0 + b.height() * 0.42));
                    rebuilt |= panel.rebuild(cx, fades);
                }
                panel.pose(cx, clock);
                (panel.patch(), rebuilt)
            }
        }
    }
}

pub enum Widget {
    Bars(Box<Live>),
    Table(Box<TableLive>),
}

impl Widget {
    pub fn family(&self) -> crate::page::Family {
        match self {
            Widget::Bars(l) => l.family(),
            Widget::Table(_) => crate::page::Family::Table,
        }
    }

    pub fn step(&mut self, cx: &Ctx<'_>, hour: f64, clock: &Clock, fades: Fades, playing: bool) -> (Patch, bool) {
        match self {
            Widget::Bars(l) => l.step(cx, hour, clock, fades, playing),
            Widget::Table(t) => t.step(cx, hour, clock, fades, playing),
        }
    }

    pub fn scene(&self) -> &scene_marks::Scene {
        match self {
            Widget::Bars(l) => l.scene(),
            Widget::Table(t) => t.panel.scene(),
        }
    }
}

pub struct FamilyPage {
    pub cfg: PageConfig,
    pub tokens: Tokens,
    pub styles: FamilyStyles,
    pub widgets: Vec<(Placement, Widget)>,
    pub hour: f64,
    pub playing: bool,
}

pub fn kinds() -> Vec<Kind> {
    let mut all: Vec<Kind> = FORMS.to_vec();
    all.push(Kind::Waiting);
    all.extend(STATES.iter().map(|&s| Kind::State(s)));
    all.extend(CHARTS.iter().map(|&c| Kind::Chart(c)));
    all
}

impl FamilyPage {
    pub fn new(cfg: PageConfig) -> Self {
        let theme = Theme::built_in(cfg.mode);
        let scale = Scale::new(cfg.scale).expect("positive scale");
        let tokens = Tokens::resolve(theme, scale);
        let styles = FamilyStyles::at(scale);
        let mut all: Vec<Option<Kind>> = kinds().into_iter().map(Some).collect();
        all.extend(TABLES.iter().map(|_| None));
        let mut tables = TABLES.iter();
        let cols = 6usize;
        let rows = all.len().div_ceil(cols);
        let s = cfg.scale;
        let (pw, ph) = (cfg.size.0 as f32, cfg.size.1 as f32);
        let gap = (12.0 * s).round();
        let cw = ((pw - gap * (cols as f32 + 1.0)) / cols as f32).floor();
        let rh = ((ph - gap * (rows as f32 + 1.0)) / rows as f32).floor();
        let widgets = all
            .into_iter()
            .enumerate()
            .map(|(i, kind)| {
                let (c, r) = ((i % cols) as f32, (i / cols) as f32);
                let x = (gap + c * (cw + gap)).round();
                let y = (gap + r * (rh + gap)).round();
                let widget = match kind {
                    Some(kind) => Widget::Bars(Box::new(Live::new(kind, (cw, rh)))),
                    None => Widget::Table(Box::new(TableLive::new(*tables.next().expect("one table per slot"), (cw, rh)))),
                };
                (Placement { rect: Rect::new(x, y, x + cw, y + rh), layer: Layer::Page }, widget)
            })
            .collect();
        FamilyPage { cfg, tokens, styles, widgets, hour: f64::from(JAN_1936 + 2000), playing: true }
    }

    pub fn look(&self) -> Look {
        look(&self.tokens)
    }

    pub fn ramps(&self) -> [(RampId, &scene_style::Ramp); 2] {
        [(crate::page::SEQUENTIAL, self.tokens.ramp(RampKind::Sequential)), (crate::page::DIVERGING, self.tokens.ramp(RampKind::Diverging))]
    }

    pub fn flags(&self) -> Vec<(ArtId, u32, u32, Vec<u8>)> {
        flags(&self.styles, &self.tokens)
    }

    pub fn step(&mut self, dt: f64, text: &TextSystem, mut out: impl FnMut(usize, &Placement, Patch)) -> StepStats {
        self.hour += dt * self.cfg.hours_per_second;
        let cx = Ctx::new(&self.tokens, &self.styles, text, crate::ctx_revision(self.cfg.mode, self.cfg.scale)).with_art(&Flags);
        let interval = (1.0 / self.cfg.hours_per_second) as f32;
        let clock = Clock { dt: dt as f32, fraction: self.hour.fract() as f32, interval, playing: self.playing, reduced: false, reset: false };
        let fades = fades(&self.tokens, interval);
        let mut stats = StepStats::default();
        for (i, (placement, live)) in self.widgets.iter_mut().enumerate() {
            let t = std::time::Instant::now();
            let (p, rebuilt) = live.step(&cx, self.hour, &clock, fades, self.playing);
            stats.panel_seconds += t.elapsed().as_secs_f64();
            stats.rebuilt += usize::from(rebuilt);
            stats.add_patch(live.family(), p.bytes());
            stats.marks += live.scene().mark_count();
            stats.records += live.scene().record_count();
            out(i, placement, p);
        }
        stats
    }
}

pub fn fades(tokens: &Tokens, interval: f32) -> Fades {
    if interval >= 1.0 / 60.0 {
        Fades { enter: tokens.motion.enter.seconds().min(interval), exit: tokens.motion.exit.seconds().min(interval) }
    } else {
        Fades::NONE
    }
}

pub fn look(tokens: &Tokens) -> Look {
    let blur = tokens.blur.get(scene_style::BlurRole::Overlay);
    Look { backdrop: BackdropSpec::ambient(&tokens.backdrop(), tokens.glass_saturation, blur * 2.0), tier: GlassTier::Full, text_gamma: text_gamma(), glass: tokens.lens }
}

pub fn flags(styles: &FamilyStyles, tokens: &Tokens) -> Vec<(ArtId, u32, u32, Vec<u8>)> {
    let (w, h) = ((styles.bars.flag_w * 2.0).round() as u32, (styles.bars.flag_h * 2.0).round() as u32);
    (0..NAMES.len()).map(|i| (ArtId(i as u32 + FLAG_BASE), w, h, flag_pixels(i, w, h, tokens))).collect()
}

pub fn single(kind: Kind, hour: i32, size: (f32, f32), mode: Mode, scale: f32, text: &TextSystem) -> Patch {
    let tokens = Tokens::resolve(Theme::built_in(mode), Scale::new(scale).expect("scale"));
    let styles = FamilyStyles::at(Scale::new(scale).expect("scale"));
    let cx = Ctx::new(&tokens, &styles, text, crate::ctx_revision(mode, scale)).with_art(&Flags);
    let mut live = Live::new(kind, size);
    live.step(&cx, f64::from(hour), &Clock::still(0.0), Fades::NONE, false).0
}

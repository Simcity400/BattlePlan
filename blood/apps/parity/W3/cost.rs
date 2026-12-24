use crate::bars::{fixed, plain};
use crate::drive::Made;
use crate::fit::Ruled;
use crate::given::{Given, arc};
use crate::marks::Pictures;
use scene_marks::{Fades, Point};
use std::fmt::Write as _;
use std::time::Instant;
use widget_bars::{Bars, BarsBuilder, BarsModel, PartSpec};
use widget_card::meter::Meters;
use widget_card::upgrades::Upgrades;
use widget_card::{Card, CardBuilder, CardModel, StateMark};
use widget_core::body::{Body, Subject};
use widget_core::model::{Paint, Spec};
use widget_core::value::Direction;
use widget_core::{Art, Clock, Ctx, Fixed, Format, FrameContent, Panel, Step, Valid, Value};
use widget_flow::Flow;
use widget_models::flow::{FlowBuilder, FlowModel, Side, Who as Node};
use widget_models::meter::{MeterBuilder, MeterModel, Who};
use widget_models::upgrades::{Branch, Held, Lead, Tree, Upgrade, UpgradesModel, Work};

const BEGIN: i32 = 60_800_000;
const SOFT: Fades = Fades { enter: 0.1, exit: 0.12 };

/// A figure of its own for each place, that changes every `period` hours, not all in the same one.
fn turned(at: usize, hour: i32, period: i32) -> i64 {
    let own = (at as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 40;
    1 + (own % 9000) as i64 + i64::from((hour - BEGIN + 50_000 + (own % 100_000) as i32) / period)
}
fn known(n: i64) -> Value {
    Value::known(fixed(n, 0))
}
fn flag(n: usize) -> Art {
    Art::new(format!("flag-chain/1/p{}", n % 24), "GER")
}
fn named(n: usize) -> String {
    format!("{} {n}", ["Germany", "United Kingdom", "Soviet Union", "Japan", "United States Of America", "Italy", "France"][n % 7])
}
fn who(n: usize) -> widget_bars::Who {
    widget_bars::Who::new(plain(&named(n)), Paint::rgb([(n * 37 % 256) as u8, (n * 91 % 256) as u8, (n * 13 % 256) as u8])).art(flag(n))
}
fn some_bars(what: &str, rows: usize, hour: i32, period: i32) -> BarsModel {
    let parts: Vec<PartSpec> = (0..8).map(|n| PartSpec::new(format!("q{n}"), ["Infantry", "Tanks", "Aircraft", "Ships", "Guns", "Trucks", "Trains", "Convoys"][n], Paint::Series(n as u8))).collect();
    let mut b = match what {
        "shares" => BarsBuilder::shares(hour, "Factories", Format::Integer, &parts),
        "paired" => BarsBuilder::butterfly(hour, "Own Losses", "Enemy Losses", Format::Amount),
        _ => BarsBuilder::race(hour, "Losses", Format::Amount),
    };
    for n in 0..rows {
        let key = format!("k{n}");
        let row = match what {
            "shares" => {
                let own: Vec<i64> = (0..8).map(|k| turned(n * 8 + k, hour, period)).collect();
                b.share_row(&key, who(n), known(own.iter().sum()), own.into_iter().enumerate().map(|(k, x)| (arc(&format!("q{k}")), known(x))))
            }
            "paired" => b.sides_row(&key, who(n), known(turned(n * 2, hour, period) * 1000), known(turned(n * 2 + 1, hour, period) * 1000)),
            _ => b.row(&key, who(n), known(turned(n, hour, period) * 1000)),
        };
        row.country("GER").detail("battle");
    }
    if what == "bars" { b.ranked().sorted(Direction::Descending).unit("Men"); }
    b.finish().unwrap()
}
fn a_flow(nodes: usize, hour: i32, period: i32) -> FlowModel {
    let mut b = FlowBuilder::bipartite(hour, "Amount", Format::Integer);
    b.headers("Senders", "Receivers");
    b.unit("Tonnes");
    for n in 0..3 { b.part(&format!("q{n}"), plain(["Oil", "Steel", "Rubber"][n]), Some(Paint::Series(n as u8))); }
    for (side, mark) in [(Side::Left, 'l'), (Side::Right, 'r')] {
        for n in 0..nodes { let _ = b.node(&format!("{mark}{n}"), side, Node::new(plain(&named(n))).paint(Paint::Series((n % 9) as u8)).art(flag(n))).country(plain("GER")); }
    }
    for n in 0..nodes {
        for k in 0..nodes.min(3) {
            let own: Vec<i64> = (0..3).map(|q| turned((n * 3 + k) * 3 + q, hour, period)).collect();
            let mut edge = b.edge(&format!("l{n}"), &format!("r{}", (n * 3 + k * 5) % nodes), known(own.iter().sum()));
            for (q, x) in own.into_iter().enumerate() { edge = edge.part(&format!("q{q}"), known(x)); }
        }
    }
    FlowModel::clone(&b.build().unwrap())
}
fn a_card(items: usize, hour: i32, period: i32) -> CardModel {
    let mut b = CardBuilder::new(hour, "Progress", Format::Integer);
    let _ = b.profile(plain("Erwin Rommel")).art(flag(1)).sub(plain("Field Marshal of the north")).state(StateMark::Running, plain("Active")).line(plain("Won 12 of 15 battles"));
    for n in 0..4 { let _ = b.hero(&format!("h{n}"), ["Attack", "Defense", "Planning", "Logistics"][n], Format::Integer, known(turned(n, hour, period))); }
    for n in 0..items {
        if n % 8 == 0 { b.section(&format!("s{n}"), plain("A Heading")); }
        if n % 4 == 3 {
            let _ = b.meter(&format!("r{n}"), None, Who { name: plain(&named(n)), art: Some(flag(n)) }, known(turned(n + 9, hour, period)), known(12_000)).sub(plain("What it is about"));
        } else {
            let _ = b.item(&format!("r{n}"), plain(&named(n))).art(flag(n)).sub(plain("In the north")).date(BEGIN - n as i32 * 100).figure("Cost", plain(&turned(n + 9, hour, period).to_string()));
        }
    }
    CardModel::clone(&b.build().unwrap())
}
fn some_meters(rows: usize, hour: i32, period: i32) -> MeterModel {
    let mut b = MeterBuilder::new(hour, "Progress", Format::Integer);
    for n in 0..rows {
        if n % 10 == 0 { let _ = b.section(&format!("s{n}"), plain("A Heading")).count(plain("10")); }
        let _ = b.meter(&format!("m{n}"), Who { name: plain(&named(n)), art: Some(flag(n)) }, known(turned(n, hour, period)), known(12_000)).sub(plain("What it is about")).note(plain("Since the first of May")).threshold(known(6000), Some(plain("Half")));
    }
    MeterModel::clone(&b.build().unwrap())
}
fn a_tree(count: usize, hour: i32, period: i32) -> UpgradesModel {
    let whole = |n: i64| Value::known(Fixed::integer(i128::from(n)));
    let branches = (0..count.div_ceil(5)).map(|b| Branch {
        key: arc(&format!("b{b}")),
        name: plain(&named(b)),
        upgrades: (0..5).map(|u| {
            let n = b * 5 + u;
            let days = turned(n, hour, period) % 30;
            Upgrade { key: arc(&format!("u{u}")), name: plain(&format!("Upgrade {}", named(n))), art: Some(flag(n)), levels: 5, held: Held::Levels((0..n % 4).map(|k| whole(i64::from(BEGIN) - 9000 * (k as i64 + 1))).collect()),
                work: (n == 2).then(|| Work { level: whole(3), done: whole(days), cost: whole(30), left: whole(30 - days), started: whole(i64::from(BEGIN) - 400), unit: arc("days") }) }
        }).collect(),
    }).collect();
    UpgradesModel { hour, tree: Spec(Tree { lead: Lead { flag: Some(flag(0)), name: plain("Abwehr"), sub: plain("Germany"), status: None, figures: Vec::new(), work: None }, branches: Ok(branches) }) }
}

enum Do {
    Nothing,
    Move(Point),
    Wheel(Point, f32),
}
struct Measured<'a, F: Made> {
    panel: Panel<F>,
    cx: Ctx<'a>,
    given: Given,
    out: String,
    phase: &'static str,
}
impl<F: Made> Measured<'_, F> {
    fn mark(&mut self, phase: &'static str) {
        self.phase = phase;
        self.given.word("mark");
        self.given.word(phase);
    }
    fn model(&mut self, now: F::Model, next: Option<F::Model>) {
        self.given.word("model");
        F::put(&now, &mut self.given);
        self.given.maybe(next.as_ref(), |g, m| F::put(m, g));
        let _ = self.panel.set_model(Valid::new(now).unwrap(), next.map(|m| Valid::new(m).unwrap()));
    }
    /// What the app does between two pictures: an input if there is one, a build where something changed, a step, and the hover card.
    fn frame(&mut self, what: Do, fraction: f32, playing: bool) {
        let clock = Clock { dt: 0.016, fraction, interval: 0.5, playing, reduced: false, reset: false };
        let g = &mut self.given;
        g.word("frame");
        match &what {
            Do::Nothing => g.word("nothing"),
            Do::Move(at) => { g.word("move"); g.float(at.x); g.float(at.y) }
            Do::Wheel(at, by) => { g.word("wheel"); g.float(at.x); g.float(at.y); g.float(*by) }
        }
        g.float(fraction);
        g.flag(playing);
        let (cx, panel) = (&self.cx, &mut self.panel);
        let begun = Instant::now();
        let asked = match what {
            Do::Nothing => Vec::new(),
            Do::Move(at) => panel.pointer_move(cx, at),
            Do::Wheel(at, by) => panel.wheel(cx, at, Point::new(0.0, by), Step::Free),
        };
        if panel.needs_rebuild(cx) { let _ = panel.rebuild(cx, SOFT); }
        let old = panel.recycle();
        let _ = panel.pose(cx, &clock);
        let card = panel.tooltip();
        let took = begun.elapsed().as_nanos();
        let _ = std::hint::black_box((asked, card));
        drop(old);
        writeln!(self.out, "{} {took}", self.phase).unwrap();
    }
    /// Until nothing glides or fades any more.
    fn still(&mut self) {
        for _ in 0..60 { self.frame(Do::Nothing, 0.0, false); }
    }
}
fn scene<F: Made>(dir: &str, name: &str, (width, height): (f32, f32), model: impl Fn(i32, i32) -> F::Model) {
    let looks = crate::fit::looks();
    let (tokens, styles) = &looks[0];
    let fresh = || {
        let mut panel = Panel::<F>::new(FrameContent { title: "Title".to_owned(), ..Default::default() }, Subject { subject: "x".to_owned(), things: "y".to_owned(), loading_label: None, pinned: false }, (width, height));
        panel.set_body(Body::Picture);
        panel
    };
    let mut m = Measured::<F> { panel: fresh(), cx: Ctx::new(tokens, styles, &Ruled, 0).with_art(&Pictures), given: Given::default(), out: String::new(), phase: "" };
    m.given.word(name.split('-').next().unwrap());
    m.given.float(width);
    m.given.float(height);
    m.mark("first");
    for _ in 0..4 {
        m.panel = fresh();
        m.given.word("new");
        m.model(model(BEGIN, 10), None);
        m.frame(Do::Nothing, 0.0, false);
    }
    m.mark("rest");
    m.still();
    for (phase, period) in [("hour-none", 1_000_000), ("hour-few", 10), ("hour-all", 1)] {
        m.model(model(BEGIN, period), None);
        m.mark("rest");
        m.still();
        m.mark(phase);
        for k in 1..=16 {
            m.model(model(BEGIN + k, period), None);
            m.frame(Do::Nothing, 0.0, false);
        }
    }
    m.mark("rest");
    m.still();
    m.mark("hour-played");
    for k in 1..=12 {
        m.model(model(BEGIN + k, 10), Some(model(BEGIN + k + 1, 10)));
        m.frame(Do::Nothing, 0.0, true);
    }
    m.mark("play");
    for k in 1..=40 { m.frame(Do::Nothing, k as f32 / 41.0, true); }
    m.mark("rest");
    m.still();
    m.mark("far");
    for k in 1..=8 {
        m.model(model(BEGIN + if k % 2 == 0 { 20 } else { 20 + 5000 * k }, 10), None);
        m.frame(Do::Nothing, 0.0, false);
    }
    m.mark("rest");
    m.still();
    m.mark("pointer");
    for k in 0..60 { m.frame(Do::Move(Point::new(width * (0.2 + 0.01 * k as f32), height * (0.2 + 0.011 * k as f32))), 0.0, false); }
    m.mark("pointer-rests");
    for _ in 0..30 { m.frame(Do::Nothing, 0.0, false); }
    m.mark("wheel");
    for k in 0..16 { m.frame(Do::Wheel(Point::new(width * 0.5, height * 0.5), if k < 10 { 40.0 } else { -40.0 }), 0.0, false); }
    m.given.word("end");
    std::fs::write(format!("{dir}/cost-{name}.given"), &m.given.text).unwrap();
    std::fs::write(format!("{dir}/cost-{name}.rust-ns"), &m.out).unwrap();
}
/// Measures the frames of widgets with that many rows, nodes, items or upgrades, such as `bars-30` or `flow-8`.
pub fn cost(dir: &str, wanted: &[String]) {
    for name in wanted {
        let (family, count) = name.split_once('-').expect("a family and a size");
        let n: usize = count.parse().expect("a size");
        let size = if n <= 12 { (500.0, 400.0) } else { (1600.0, 900.0) };
        match family {
            "flow" => scene::<Flow>(dir, name, size, |hour, period| a_flow(n, hour, period)),
            "card" => scene::<Card>(dir, name, size, |hour, period| a_card(n, hour, period)),
            "meters" => scene::<Meters>(dir, name, size, |hour, period| some_meters(n, hour, period)),
            "upgrades" => scene::<Upgrades>(dir, name, size, |hour, period| a_tree(n, hour, period)),
            _ => scene::<Bars>(dir, name, size, |hour, period| some_bars(family, n, hour, period)),
        }
    }
}

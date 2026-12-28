use crate::drive::Made;
use crate::fit::Ruled;
use crate::given::{Given, arc};
use crate::kit::{fixed, plain};
use crate::marks::Pictures;
use scene_marks::{Fades, Point};
use std::fmt::Write as _;
use std::time::Instant;
use widget_core::body::{Body, Subject};
use widget_core::drill::{Drillable, Into as Opened};
use widget_core::model::Paint;
use widget_core::{Art, Clock, Ctx, Format, FrameContent, Panel, Step, TextValue, Valid, Value};
use widget_heat::breakdown::{Breakdown, BreakdownBuilder, BreakdownModel, Form, Who};
use widget_heat::{HeatLanes, HeatMatrix, LaneHead, LanesBuilder, LanesModel, Head, Entry, MatrixBuilder, MatrixModel, Scale, Tile};

const BEGIN: i32 = 60_800_000;
const SOFT: Fades = Fades { enter: 0.1, exit: 0.12 };

fn turned(at: u64, hour: i32, period: i32) -> i64 {
    let own = at.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 40;
    1 + (own % 900) as i64 + i64::from((hour - BEGIN + 50_000 + (own % 100_000) as i32) / period)
}
fn flag(n: usize) -> Art {
    Art::new(format!("flag-chain/1/p{}", n % 7), "GER")
}
fn named(n: usize) -> TextValue {
    plain(["Germany", "United Kingdom", "Soviet Union", "Japan", "United States Of America", "Italy", "France"][n % 7])
}
fn a_breakdown(form: Form, tops: usize, hour: i32, period: i32) -> BreakdownModel {
    let mut b = BreakdownBuilder::new(hour, form, "Amount", Format::Integer);
    b.title("Losses").unit("Men");
    let of = |n: usize, k: usize| turned((n * 8 + k) as u64 + 1, hour, period) * if n % 5 == 0 { 40 } else { 1 };
    let sum = |n: usize| (0..4).map(|k| of(n, k)).sum::<i64>();
    b.whole(Value::known(fixed((0..tops).map(sum).sum(), 0)));
    for n in 0..tops {
        let key = format!("p{n}");
        let _ = b.part(&key, Who { name: named(n), paint: Some(Paint::Series((n % 9) as u8)), art: Some(flag(n)) }, Value::known(fixed(sum(n), 0)));
        for k in 0..4 { let _ = b.child(&key, &format!("c{k}"), Who { name: named(k), paint: None, art: None }, Value::known(fixed(of(n, k), 0))); }
    }
    BreakdownModel::clone(&b.build().unwrap())
}
fn a_matrix(rows: usize, columns: usize, hour: i32, period: i32) -> MatrixModel {
    let mut b = MatrixBuilder::new(hour, Scale::sequential(Format::Amount).unit("Men"));
    b.total("Total", Format::Amount, "Rest").axes("Giver", "Taker").drill("What It Is Made Of", "Losses", "Men");
    let head = |n: usize| Head::new(named(n)).art(flag(n)).short("GER");
    for c in 0..columns { b.column(&format!("k{c}"), head(c)); }
    for r in 0..rows {
        let of = |c: usize| if c == r { 0 } else { turned((r * 1000 + c) as u64, hour, period) * 37 };
        let mut row = b.row(&format!("k{r}"), head(r)).margin(Value::known(fixed((0..columns).map(of).sum(), 0)));
        for c in (0..columns).filter(|c| *c != r) { row = row.cell(&format!("k{c}"), Entry::value(Value::known(fixed(of(c), 0)))); }
    }
    MatrixModel::clone(&b.build().unwrap())
}
fn some_lanes(lanes: usize, runs: usize, hour: i32) -> LanesModel {
    let start = BEGIN - 40_000;
    let mut b = LanesBuilder::new(hour, (start, hour.max(BEGIN + 10_000)), Scale::sequential(Format::Integer).unit("Ships"));
    let into = |n: usize| (arc(&format!("l{n}")), Opened { ids: vec![arc(&format!("l{n}"))], name: arc("name"), title: arc("title"), view: None });
    b.drill(Drillable { trail: Vec::new(), parts: (0..lanes).map(into).collect(), share: None, held: Vec::new(), moved: None });
    for n in 0..lanes { b.lane(&format!("l{n}"), LaneHead::new(named(n)).art(flag(n))); }
    let long = 40_000 / runs as i32;
    let mut all: Vec<(i32, usize, usize)> = (0..runs * 2).flat_map(|k| (0..lanes).map(move |n| (start + k as i32 * long + (n as i32 * 7) % long, n, k))).filter(|run| run.0 <= hour).collect();
    all.sort_unstable();
    for (first, n, k) in all {
        let last = first + long - 1 - (n as i32 + k as i32) % 5;
        b.run(&format!("l{n}"), first, (last <= hour).then_some(last), Tile::Level(Value::known(fixed(turned((n * 1000 + k) as u64, first, 1), 0))));
    }
    LanesModel::clone(&b.build().unwrap())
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
    const FEW: i32 = 500;
    m.mark("first");
    for _ in 0..4 {
        m.panel = fresh();
        m.given.word("new");
        m.model(model(BEGIN, FEW), None);
        m.frame(Do::Nothing, 0.0, false);
    }
    m.mark("rest");
    m.still();
    m.mark("hour");
    for k in 1..=12 {
        m.model(model(BEGIN + k, FEW), Some(model(BEGIN + k + 1, FEW)));
        m.frame(Do::Nothing, 0.0, true);
    }
    m.mark("play");
    for k in 1..=40 { m.frame(Do::Nothing, k as f32 / 41.0, true); }
    m.mark("rest");
    m.still();
    m.mark("hour-all");
    for k in 13..=20 {
        m.model(model(BEGIN + k, 1), None);
        m.frame(Do::Nothing, 0.0, false);
    }
    m.mark("far");
    for k in 1..=8 {
        m.model(model(BEGIN + if k % 2 == 0 { 20 } else { 20 + 5000 * k }, FEW), None);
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
pub fn cost(dir: &str, wanted: &[String]) {
    let small = (500.0, 400.0);
    let large = (1600.0, 900.0);
    for name in wanted {
        let (family, count) = name.split_once('-').expect("a family and a size");
        let n: usize = count.parse().expect("a size");
        let size = if n <= 14 { small } else { large };
        match family {
            "parts" => scene::<Breakdown>(dir, name, size, |hour, period| a_breakdown(Form::Parts, n, hour, period)),
            "ring" => scene::<Breakdown>(dir, name, size, |hour, period| a_breakdown(Form::Ring, n, hour, period)),
            "mosaic" => scene::<Breakdown>(dir, name, size, |hour, period| a_breakdown(Form::Mosaic, n, hour, period)),
            "matrix" => scene::<HeatMatrix>(dir, name, size, |hour, period| a_matrix(n, n, hour, period)),
            _ => scene::<HeatLanes>(dir, name, size, |hour, _| some_lanes(n, 60, hour)),
        }
    }
}

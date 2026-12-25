use crate::drive::{Act, Beat, Head, Stage};
use crate::given::{Given, RawColumn, RawRow, RawTable, known};
use crate::p::Draws;
use crate::tables::{COUNTRIES, LABELS, THINGS, a_table, finish, later};
use scene_marks::{Point, Rect};
use std::fmt::Write as _;
use widget_core::model::RowKey;
use widget_core::panel::PanelView;
use widget_core::value::Direction;
use widget_core::{Art, Fixed, Format, Mods, Nav, Step, Value};
use widget_models::table::model::LogLook;
use widget_models::table::{BarsMode, Figure, Kind, Look, Order, RowInfo, TableCell, TableSpec, Who};

const HOUR: i32 = 60_800_000;
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Ranking,
    Tree,
    Log,
}
fn figure(d: &mut Draws, at: usize) -> TableCell {
    TableCell::Figure(Figure::of(Value::known(Fixed::integer(d.below(if at % 2 == 0 { 900 } else { 2_000_000 }) as i128))).into())
}
fn cell(d: &mut Draws, kind: Kind, at: usize, row: usize) -> TableCell {
    let (tag, name) = COUNTRIES[row % COUNTRIES.len()];
    match kind {
        Kind::Who => TableCell::Who(Box::new(Who { art: Some(Art::new(format!("flag-chain/1/p{}", row % 24), tag)), ..Who::new(known(&format!("{name} {row}"))) })),
        Kind::Text => TableCell::Text(known(&format!("{} {}", THINGS[row % THINGS.len()], row / 7)), None),
        Kind::Date => TableCell::Hour(Value::known(Fixed::integer(i128::from(HOUR - 90_000 + row as i32 * 7)))),
        _ => figure(d, at),
    }
}
fn kinds(shape: Shape) -> &'static [Kind] {
    match shape {
        Shape::Log => &[Kind::Date, Kind::Who, Kind::Text, Kind::Figure, Kind::Figure],
        _ => &[Kind::Who, Kind::Text, Kind::Figure, Kind::Figure, Kind::Figure, Kind::Figure, Kind::Figure, Kind::Figure],
    }
}
fn a_row(d: &mut Draws, shape: Shape, row: usize) -> RawRow {
    let mut info = RowInfo::named(known("A Name"));
    match shape {
        Shape::Log => info.hour = Some(HOUR - 90_000 + row as i32 * 7),
        Shape::Tree if row % 8 > 0 => info.parent = Some(RowKey::from(format!("row-{}", row - row % 8).as_str())),
        Shape::Tree => (info.branch, info.open) = (true, row % 16 == 0),
        Shape::Ranking => {}
    }
    RawRow { key: format!("row-{row}"), named: false, info, cells: kinds(shape).iter().enumerate().map(|(at, &kind)| Some(cell(d, kind, at, row))).collect() }
}
fn table(d: &mut Draws, shape: Shape, rows: usize) -> RawTable {
    let columns: Vec<RawColumn> = kinds(shape)
        .iter()
        .enumerate()
        .map(|(at, &kind)| {
            let mut look = Look::of(kind);
            look.priority = at as u16 + 1;
            look.bars = kind == Kind::Figure && shape != Shape::Log;
            if at == 0 {
                look.pinned = true;
                look.hideable = false;
            }
            RawColumn { key: format!("c{at}").into(), label: LABELS[at].into(), format: Format::Integer, look, absent: None }
        })
        .collect();
    let rows = (0..rows).map(|row| a_row(d, shape, row)).collect();
    let spec = if shape == Shape::Log {
        TableSpec { order: Order::Product, bars: BarsMode::Off, log: Some(LogLook { by_date: true, feed: None }), ..TableSpec::default() }
    } else {
        TableSpec { sort: Some((3, Direction::Descending)), ..TableSpec::default() }
    };
    RawTable { hour: HOUR, log: (shape == Shape::Log).then_some(None), spec, columns, rows }
}
fn change(d: &mut Draws, shape: Shape, own: &mut RawTable, one_in: u64) {
    own.hour += 1;
    if shape == Shape::Log {
        let at = own.rows.len();
        own.rows.push(a_row(d, shape, at));
        return;
    }
    for row in &mut own.rows {
        for at in 2..8 {
            if d.one_in(one_in) {
                row.cells[at] = Some(figure(d, at));
            }
        }
    }
}
fn still(dt: f32, playing: bool) -> Beat {
    Beat { dt, fraction: if playing { 0.4 } else { 0.0 }, interval: 0.5, playing, reduced: false, reset: false, fades: false }
}
fn mark(stage: &mut Stage, marks: &mut Vec<String>, name: &str) {
    marks.push(name.to_owned());
    stage.given.n(16);
    stage.times.push((0, 0));
}

pub fn bench(dir: &str) {
    let sizes = std::env::var("ROWS").unwrap_or("ranking-60,ranking-256,ranking-700,ranking-5000,tree-256,log-256,log-5000".into());
    let steps: usize = std::env::var("STEPS").ok().and_then(|own| own.parse().ok()).unwrap_or(20);
    for name in sizes.split(',') {
        let (kind, count) = name.split_once('-').expect("a kind and a number of rows");
        let shape = match kind {
            "tree" => Shape::Tree,
            "log" => Shape::Log,
            _ => Shape::Ranking,
        };
        let (mut d, mut stage, mut marks) = (Draws::new("bench"), Stage::new(), Vec::new());
        stage.quiet = true;
        let head = Head { title: "Divisions".into(), measure: None, icon: None, pane: false };
        stage.begin(name, 0, (900.0, 500.0), &head, Vec::new(), Vec::new());
        let mut own = table(&mut d, shape, count.parse().unwrap());
        stage.show(own.clone(), None);
        mark(&mut stage, &mut marks, "the first build");
        stage.build(false);
        stage.beat(still(1.0, false));
        let heads: Vec<Rect> = stage.panel.layout().unwrap().heads.iter().map(|head| head.rect).collect();
        let middle = |r: Rect| Point::new(((r.x0 + r.x1) * 0.5).round(), ((r.y0 + r.y1) * 0.5).round());
        let on_row = |step: usize| Point::new(heads[2].x0 + 10.0, heads[0].y1 + 12.0 + (step % 9) as f32 * 30.0);
        for (name, one_in) in [("an hour, 1 of 20 figures is another", 20), ("an hour, nothing else is another", 0), ("a far jump, every figure is another", 1)] {
            mark(&mut stage, &mut marks, name);
            for _ in 0..steps {
                if one_in == 0 { own.hour += 1 } else { change(&mut d, shape, &mut own, one_in) }
                stage.show(own.clone(), None);
                stage.beat(still(0.016, false));
            }
        }
        for _ in 0..30 {
            stage.beat(still(0.1, false));
        }
        mark(&mut stage, &mut marks, "the pointer from row to row");
        for step in 0..steps {
            stage.act(Act::Move(on_row(step)));
            stage.beat(still(0.016, false));
        }
        mark(&mut stage, &mut marks, "an hour with the pointer on a row");
        for _ in 0..steps {
            change(&mut d, shape, &mut own, 20);
            stage.show(own.clone(), None);
            stage.beat(still(0.016, false));
        }
        for _ in 0..30 {
            stage.beat(still(0.1, false));
        }
        mark(&mut stage, &mut marks, "the pointer from head to head");
        for step in 0..steps {
            stage.act(Act::Move(middle(heads[1 + step % 4])));
            stage.beat(still(0.016, false));
        }
        mark(&mut stage, &mut marks, "the wheel");
        for step in 0..steps {
            stage.act(Act::Wheel(on_row(0), Point::new(0.0, if step % 7 == 6 { -200.0 } else { 40.0 }), Step::Free));
            stage.beat(still(0.016, false));
        }
        stage.act(Act::Leave);
        stage.act(Act::Focus(true));
        stage.beat(still(1.0, false));
        mark(&mut stage, &mut marks, "a key down");
        for step in 0..steps {
            stage.act(Act::Key(Nav::Down, Mods::default(), step as u64 * 400));
            stage.beat(still(0.016, false));
        }
        for _ in 0..30 {
            stage.beat(still(0.1, false));
        }
        mark(&mut stage, &mut marks, "an hour while it plays, with the next one");
        let mut next = own.clone();
        for _ in 0..steps {
            own = next.clone();
            change(&mut d, shape, &mut next, 20);
            stage.show(own.clone(), Some(next.clone()));
            stage.beat(still(0.016, true));
        }
        mark(&mut stage, &mut marks, "end");
        stage.given.n(0);
        write(dir, &format!("bench-{name}"), &stage.given);
        let mut text = String::new();
        for name in &marks {
            writeln!(text, "mark {name}").unwrap();
        }
        for (kind, time) in &stage.times {
            writeln!(text, "{kind} {time} 0").unwrap();
        }
        std::fs::write(format!("{dir}/bench-{name}.rust"), text).unwrap();
        println!("bench-{name}: {} times", stage.times.len());
    }
}
fn write(dir: &str, name: &str, given: &Given) {
    let bytes: Vec<u8> = given.0.iter().flat_map(|value| value.to_le_bytes()).collect();
    std::fs::write(format!("{dir}/{name}.draws"), bytes).unwrap();
}

pub fn keep(dir: &str, count: u64) {
    for part in 0..8u64 {
        let (mut d, mut given) = (Draws::new(&format!("keep-{part}")), Given::default());
        for _ in 0..count {
            let hour = d.hour();
            let mut table = a_table(&mut d, hour);
            finish(&mut d, &mut table);
            let next = d.maybe(|d| later(d, &table));
            given.n(1);
            given.table(&table);
            given.maybe(next.as_ref(), Given::table);
        }
        given.n(0);
        write(dir, &format!("keep-{part}"), &given);
    }
}

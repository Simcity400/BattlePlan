use crate::bars::{a_figure, a_text, plain};
use crate::drive::{Around, Made, drive};
use crate::fit::a_name;
use crate::given::{Given, arc, reason};
use crate::marks::an_art;
use crate::p::Draws;
use widget_card::upgrades::Upgrades;
use widget_core::model::{Cell, Spec};
use widget_core::{Art, Fixed, Format, TextValue, Value};
use widget_models::upgrades::{Branch, Figure, Held, Lead, Tree, Upgrade, UpgradesModel, Work};

fn put_reading(g: &mut Given, cell: &Cell) {
    match cell {
        Cell::Value(x) => { g.word("figure"); g.value(x) }
        Cell::Text(x) => { g.word("words"); g.name(x) }
        _ => panic!("no such figure is drawn"),
    }
}
pub fn put_upgrades(m: &UpgradesModel, g: &mut Given) {
    let lead = &m.tree.0.lead;
    g.int(m.hour);
    g.maybe(lead.flag.as_ref(), Given::art);
    g.name(&lead.name);
    g.name(&lead.sub);
    g.maybe(lead.status.as_ref(), Given::name);
    g.all(lead.figures.iter(), |g, f| {
        g.word(&f.label);
        put_reading(g, &f.value);
        g.maybe(f.of.as_ref(), put_reading);
        g.format(&f.format);
        g.flag(f.compact);
    });
    let branches = match &m.tree.0.branches {
        Err(why) => { g.word("lost"); g.word(why.as_str()); return }
        Ok(branches) => branches,
    };
    g.word("branches");
    g.all(branches.iter(), |g, b| {
        g.word(&b.key);
        g.name(&b.name);
        g.all(b.upgrades.iter(), |g, u| {
            g.word(&u.key);
            g.name(&u.name);
            g.maybe(u.art.as_ref(), Given::art);
            g.int(u.levels);
            match &u.held {
                Held::Levels(levels) => { g.word("levels"); g.all(levels.iter(), Given::value) }
                Held::NotRecorded(why) => { g.word("lost"); g.word(why.as_str()) }
            }
            g.maybe(u.work.as_ref(), |g, w| {
                for x in [&w.level, &w.done, &w.cost, &w.left, &w.started] { g.value(x) }
                g.word(&w.unit);
            });
        });
    });
}
impl Made for Upgrades {
    fn put(model: &UpgradesModel, given: &mut Given) {
        put_upgrades(model, given);
    }
}

fn whole(n: i64) -> Value {
    Value::known(Fixed::integer(i128::from(n)))
}
fn an_hour(d: &mut Draws, most: i32) -> Value {
    let x = Fixed::integer(i128::from(most) - i128::from(d.below(20_000)));
    match d.below(12) {
        0 => Value::NotRecorded(reason("lost")),
        1 => Value::Partial { value: x, reason: reason("some"), bound: widget_core::Bound::AtLeast },
        2 => Value::Pending(reason("later")),
        _ => Value::known(x),
    }
}
struct Thing {
    name: TextValue,
    art: Option<Art>,
    levels: u32,
}
struct World {
    seed: u64,
    name: String,
    sub: String,
    flag: Option<Art>,
    branches: Vec<(TextValue, Vec<Thing>)>,
}
fn a_world(d: &mut Draws) -> World {
    let most = [0, 1, 4, 9][d.below(4) as usize];
    let branches = (0..d.below(6)).map(|_| {
        let name = if d.one_in(4) { "Branch Of The Many Long Words".to_owned() } else { a_name(d) };
        let things = (0..d.below(most + 1)).map(|_| {
            let name = if d.one_in(3) { "Passive Defense Against Everything Else".to_owned() } else { a_name(d) };
            Thing { name: a_text(d, &name), art: (!d.one_in(5)).then(|| an_art(d)), levels: 1 + d.below(5) as u32 }
        }).collect();
        (a_text(d, &name), things)
    }).collect();
    World { seed: d.next(), name: a_name(d), sub: a_name(d), flag: (!d.one_in(5)).then(|| an_art(d)), branches }
}
fn a_model(d: &mut Draws, w: &World, held: &[u32], done: i64, hour: i32) -> UpgradesModel {
    let mut o = Draws::new(&w.seed.to_string());
    let is_lost = o.one_in(9);
    let has_status = o.one_in(6);
    let mut left = o.below(12);
    let cost = 1 + o.below(60) as i64;
    let level = if o.one_in(6) { Value::NotRecorded(reason("no level")) } else { whole(1 + o.below(5) as i64) };
    let figures = (0..o.below(4)).map(|n| {
        let format = [Format::Integer, Format::Amount, Format::Percent2][o.below(3) as usize].clone();
        let of = o.one_in(2);
        let value = if o.one_in(4) { Cell::Text(a_text(d, "3.25")) } else { Cell::Value(a_figure(d, 400, 2, false)) };
        let of = of.then(|| if o.one_in(6) { Cell::Text(a_text(d, "five")) } else { Cell::Value(a_figure(d, 900, 0, false)) });
        Figure { label: arc(["Defense", "Operatives", "Networks Of Spies"][n as usize]), value, of, format, compact: n == 1 }
    }).collect();
    let mut number = 0;
    let branches = w.branches.iter().enumerate().map(|(b, (name, things))| Branch {
        key: arc(&format!("b{b}")),
        name: name.clone(),
        upgrades: things.iter().enumerate().map(|(u, own)| {
            let count = held[number].min(own.levels);
            number += 1;
            let mut past = Draws::new(&format!("{} {b} {u}", w.seed));
            let held = if past.one_in(14) { Held::NotRecorded(reason("not in the save")) } else { Held::Levels((0..count).map(|_| an_hour(&mut past, 60_000)).collect()) };
            let is_working = left == 0;
            left = if left == 0 { u64::MAX } else { left - 1 };
            let work = is_working.then(|| Work {
                level: level.clone(),
                done: if o.one_in(8) { a_figure(d, 60, 0, false) } else { Value::known(crate::bars::fixed(done * 10 + i64::from(hour % 10), 1)) },
                cost: if o.one_in(8) { a_figure(d, 60, 0, false) } else { whole(cost) },
                left: if o.one_in(8) { a_figure(d, 60, 0, false) } else { whole((cost - done).max(0)) },
                started: an_hour(&mut past, 60_000),
                unit: arc("days"),
            });
            Upgrade { key: arc(&format!("u{u}")), name: own.name.clone(), art: own.art.clone(), levels: own.levels, held, work }
        }).collect(),
    }).collect();
    let lead = Lead { flag: w.flag.clone(), name: plain(&w.name), sub: a_text(d, &w.sub), status: has_status.then(|| a_text(d, "Not Created")), figures, work: None };
    UpgradesModel { hour, tree: Spec(Tree { lead, branches: if is_lost { Err(reason("the tree of upgrades is not in this recording, and nobody can say why it is not there")) } else { Ok(branches) } }) }
}
pub fn upgrades(d: &mut Draws, given: &mut Given, out: &mut String) {
    some_upgrades(d, given, out, false);
}
/// Trees that mostly stay as they are from hour to hour, as they do in a campaign.
pub fn calm(d: &mut Draws, given: &mut Given, out: &mut String) {
    some_upgrades(d, given, out, true);
}
fn some_upgrades(d: &mut Draws, given: &mut Given, out: &mut String, is_calm: bool) {
    crate::drive::survivors(260, d, given, out, |d, given, out| {
        let world = a_world(d);
        let count = world.branches.iter().map(|(_, things)| things.len()).sum::<usize>();
        let mut held: Vec<u32> = (0..count).map(|_| d.below(4) as u32).collect();
        let mut done = d.below(30) as i64;
        let mut last: Option<UpgradesModel> = None;
        let around = Around { withheld: vec![], history: false, start: None };
        drive::<Upgrades>(d, given, out, &around, |d, hour, _| {
            if let Some(own) = last.as_ref().filter(|_| is_calm && !d.one_in(4)) {
                let at = |hour: i32| UpgradesModel { hour, ..own.clone() };
                return (at(hour), d.one_in(2).then(|| at(hour + 1)));
            }
            if count > 0 && d.one_in(3) { let at = d.below(count as u64) as usize; held[at] += 1; }
            done += d.below(3) as i64;
            let model = a_model(d, &world, &held, done, hour);
            let next = d.one_in(2).then(|| a_model(d, &world, &held, done, hour + 1));
            last = Some(model.clone());
            (model, next)
        });
    });
}

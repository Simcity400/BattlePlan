use crate::drive::{Act, Beat, Head, NAVS, Stage};
use crate::given::RawTable;
use crate::p::Draws;
use crate::tables::{a_table, finish, later};
use scene_marks::{Key, Point, Rect};
use scene_style::Density;
use std::collections::BTreeMap;
use std::sync::Arc;
use widget_core::model::RowKey;
use widget_core::value::Direction;
use widget_core::{Art, Mods, Nav, Step};
use widget_core::panel::PanelView;
use widget_models::table::{BarsMode, Choices, ColumnChoice, Inherited};

fn pick<T: Copy>(d: &mut Draws, all: &[T]) -> T {
    all[d.below(all.len() as u64) as usize]
}
pub fn a_head(d: &mut Draws) -> Head {
    Head {
        title: pick(d, &["Divisions", "Divisions", "Losses By Cause", ""]).to_owned(),
        measure: d.maybe(|d| pick(d, &["Pane", "Divisions", "Germany"]).to_owned()),
        icon: d.maybe(|d| {
            let name = pick(d, &["swords", "globe", "table"]);
            Art::new(format!("icon:{name}"), name)
        }),
        pane: d.one_in(8),
    }
}
fn a_size(d: &mut Draws) -> (f32, f32) {
    (120.0 + d.below(800) as f32, 90.0 + d.below(520) as f32)
}
const PAGES: [(f32, f32); 4] = [(800.0, 500.0), (1100.0, 700.0), (1700.0, 950.0), (2600.0, 1300.0)];

pub fn a_choice(d: &mut Draws, stage: &mut Stage, table: &RawTable) {
    let keys: Vec<Arc<str>> = table.columns.iter().map(|own| own.key.clone()).collect();
    let key = |d: &mut Draws| if d.one_in(20) { "nothing".into() } else { keys[d.below(keys.len() as u64) as usize].clone() };
    let sort = d.one_in(2).then(|| (key(d), if d.one_in(2) { Direction::Ascending } else { Direction::Descending }));
    let density = d.one_in(3).then(|| pick(d, &[Density::Compact, Density::Normal, Density::Comfortable]));
    let bars = d.one_in(4).then(|| pick(d, &[BarsMode::Off, BarsMode::Sorted, BarsMode::All]));
    let rank = d.one_in(4).then(|| d.one_in(2));
    let mut order: Vec<Arc<str>> = Vec::new();
    if d.one_in(4) {
        for _ in 0..d.below(4) {
            let own = key(d);
            if !order.contains(&own) {
                order.push(own);
            }
        }
    }
    let mut columns = BTreeMap::new();
    if d.one_in(2) {
        for _ in 0..d.below(4) {
            let own = key(d);
            let choice = ColumnChoice { shown: d.one_in(2).then(|| d.one_in(2)), names: d.one_in(3).then(|| d.one_in(2)), width: d.one_in(3).then(|| 20 + d.below(400) as u16) };
            if choice != ColumnChoice::default() {
                columns.insert(own, choice);
            }
        }
    }
    let inherited = Inherited { density: d.one_in(8).then_some(Density::Compact), bars: d.one_in(8).then_some(BarsMode::Off), rank: d.one_in(8).then(|| d.one_in(2)) };
    let choices = Choices { density, bars, rank, order: order.into(), columns: Arc::new(columns), inherited, ..Choices::default() };
    let mut open = BTreeMap::new();
    for row in &table.rows {
        if (row.info.branch || row.info.fold.is_some()) && d.one_in(3) {
            open.insert(RowKey::from(row.key.as_str()), d.one_in(2));
        }
    }
    let top = d.one_in(4).then(|| 1 + d.below(30) as u32);
    stage.choose(sort, &choices, &open, top);
}
struct Hand {
    last: Point,
    now: u64,
    focused: bool,
}
fn a_place(d: &mut Draws, stage: &mut Stage) -> Point {
    let (wide, high) = stage.size;
    let random = Point::new(d.below(wide as u64) as f32, d.below(high as u64) as f32);
    let kind = d.below(9);
    let scene = stage.panel.scene_mut();
    let within = |d: &mut Draws, r: Rect| Point::new((r.x0 + r.width() * d.below(101) as f32 / 100.0).round(), (r.y0 + r.height() * d.below(101) as f32 / 100.0).round());
    match kind {
        0 => random,
        1..=4 => {
            let mut keys: Vec<Key> = scene.hit_keys().collect();
            keys.sort_by_key(|key| key.0);
            keys.dedup();
            let Some(&key) = keys.get(d.below(keys.len().max(1) as u64) as usize) else { return random };
            scene.extent(key).map_or(random, |r| within(d, r))
        }
        _ => {
            let nodes = scene.semantics();
            let Some(node) = nodes.get(d.below(nodes.len().max(1) as u64) as usize) else { return random };
            within(d, node.bounds)
        }
    }
}
fn some_acts(d: &mut Draws, stage: &mut Stage, hand: &mut Hand) {
    let at = a_place(d, stage);
    hand.now += d.below(900);
    let has_subjects = stage.table.as_ref().is_some_and(|own| own.spec.picks.is_some());
    let kind = if has_subjects && d.one_in(3) { 18 } else { d.below(18) };
    let still = if d.one_in(3) { at } else { hand.last };
    let mut last = at;
    let acts: Vec<Act> = match kind {
        0..=3 => vec![Act::Move(at)],
        4 => vec![Act::Leave],
        5 => {
            last = still;
            vec![Act::Move(still), Act::Press(still, !d.one_in(4))]
        }
        6 => {
            last = still;
            vec![Act::Move(still), Act::Release(still, !d.one_in(4))]
        }
        7..=9 => vec![Act::Move(at), Act::Press(at, true), Act::Release(at, true)],
        10 | 11 => {
            last = Point::new(at.x + d.below(300) as f32 - 150.0, at.y + d.below(120) as f32 - 60.0);
            vec![Act::Move(at), Act::Press(at, true), Act::Move(last), Act::Release(last, true)]
        }
        12 => {
            let by = Point::new(if d.one_in(3) { d.below(400) as f32 - 200.0 } else { 0.0 }, d.below(500) as f32 - 200.0);
            let turns = d.below(7) as i32 - 3;
            vec![Act::Wheel(at, by, match d.below(5) {
                0 => Step::Notches(turns),
                1 => Step::Pages(turns),
                _ => Step::Free,
            })]
        }
        13 | 14 => {
            let mut keys = Vec::new();
            for _ in 0..1 + d.below(3) {
                hand.now += d.below(300);
                let nav = if d.one_in(8) { Nav::Char(pick(d, &['g', 's', '1', 'h', 'c', ' '])) } else { pick(d, &NAVS) };
                keys.push(Act::Key(nav, Mods { shift: d.one_in(9), ctrl: d.one_in(9), alt: d.one_in(20) }, hand.now));
            }
            last = hand.last;
            keys
        }
        15 => {
            hand.focused = !hand.focused;
            last = hand.last;
            vec![Act::Focus(hand.focused)]
        }
        18 => {
            let heads: Vec<Rect> = stage.panel.layout().map_or_else(Vec::new, |laid| laid.heads.iter().map(|head| head.rect).collect());
            if heads.is_empty() {
                return;
            }
            let from = heads[d.below(heads.len() as u64) as usize];
            let to = heads[d.below(heads.len() as u64) as usize];
            let middle = |r: Rect| Point::new(((r.x0 + r.x1) * 0.5).round(), ((r.y0 + r.y1) * 0.5).round());
            last = middle(to);
            vec![Act::Move(middle(from)), Act::Press(middle(from), true), Act::Move(last), Act::Release(last, true)]
        }
        16 => {
            let nodes = stage.panel.scene_mut().semantics();
            last = hand.last;
            let Some(node) = nodes.get(d.below(nodes.len().max(1) as u64) as usize) else { return };
            vec![Act::Activate(node.key), Act::Leave]
        }
        _ => {
            last = hand.last;
            vec![Act::Key(Nav::Char('c'), Mods { shift: false, ctrl: true, alt: false }, hand.now)]
        }
    };
    hand.last = last;
    let is_log = stage.table.as_ref().is_some_and(|own| own.log.is_some());
    for act in acts {
        stage.act(act);
        if is_log || d.one_in(3) {
            let beat = a_beat(d, false);
            stage.beat(beat);
        }
    }
}
pub fn a_beat(d: &mut Draws, first: bool) -> Beat {
    Beat {
        dt: pick(d, &[0.0, 0.016, 0.05, 0.3, 1.0]),
        fraction: pick(d, &[0.0, 0.3, 0.8, 1.0]),
        interval: pick(d, &[0.05, 0.5, 2.0, f32::INFINITY]),
        playing: d.one_in(2),
        reduced: d.one_in(8),
        reset: first || d.one_in(40),
        fades: !d.one_in(4),
    }
}
pub fn turn(d: &mut Draws, stage: &mut Stage, step: u64) {
    if d.one_in(3) {
        let on = d.one_in(2);
        let size = if on { pick(d, &PAGES) } else { a_size(d) };
        stage.resize(size, on);
    }
    if step == 0 && d.one_in(3) || d.one_in(4) {
        if let Some(table) = stage.table.clone() {
            a_choice(d, stage, &table);
        }
    }
    if d.one_in(8) {
        let zoom = pick(d, &[1.0, 0.8, 1.25, 1.5]);
        stage.zoom(zoom);
    }
    if d.one_in(8) {
        let on = d.one_in(2);
        stage.names(on);
    }
    if d.one_in(9) {
        let on = d.one_in(2);
        stage.footers(on);
    }
    if d.one_in(12) {
        stage.turn_look();
    }
    if d.one_in(6) {
        let other = d.one_in(4);
        stage.art_came(other);
    }
}
fn one(d: &mut Draws, stage: &mut Stage, number: u64) {
    let (look, size, head) = (d.below(2) as usize, a_size(d), a_head(d));
    let withheld = if d.one_in(4) { vec!["ship"] } else { Vec::new() };
    let collected = if d.one_in(2) { ["GER", "r1", "r4"].map(|key| Arc::from(widget_core::ctx::collected_key("compare", "divisions", key))).into() } else { Vec::new() };
    stage.begin(&number.to_string(), look, size, &head, withheld, collected);
    let hour = d.hour();
    let mut table = a_table(d, hour);
    finish(d, &mut table);
    let mut hand = Hand { last: Point::new(0.0, 0.0), now: 0, focused: false };
    for step in 0..5 {
        let is_wheeled = step > 0 && table.log.is_some() && d.one_in(3);
        if is_wheeled {
            let at = a_place(d, stage);
            stage.act(Act::Wheel(at, Point::new(0.0, d.below(400) as f32 - 100.0), Step::Free));
        }
        if step > 0 && (is_wheeled || d.one_in(2)) {
            table = match (&stage.next, d.one_in(3)) {
                (Some(next), false) => next.clone(),
                _ => later(d, &table),
            };
        }
        if step == 0 || stage.table.as_ref().is_none_or(|own| own.hour != table.hour) || d.one_in(6) {
            let next = d.maybe(|d| later(d, &table));
            if !stage.show(table.clone(), next) {
                match &stage.table {
                    Some(own) => table = own.clone(),
                    None => return,
                }
            }
        }
        turn(d, stage, step);
        let soft = !d.one_in(3);
        stage.build(soft);
        let beat = a_beat(d, step == 0);
        stage.beat(beat);
        for _ in 0..d.below(5) {
            some_acts(d, stage, &mut hand);
        }
        for _ in 0..d.below(3) {
            if d.one_in(3) {
                let hour = stage.table.as_ref().unwrap().hour + 1 + d.below(40) as i32;
                stage.retime(hour);
                table.hour = stage.table.as_ref().unwrap().hour;
            }
            let beat = a_beat(d, false);
            stage.beat(beat);
        }
    }
}
pub fn tables(d: &mut Draws, stage: &mut Stage, first: u64, count: u64) {
    for number in first..first + count {
        one(d, stage, number);
    }
}
const SIZES: [(f32, f32, bool); 3] = [(380.0, 260.0, false), (840.0, 520.0, false), (1700.0, 950.0, true)];
pub fn real(d: &mut Draws, stage: &mut Stage, name: &str, title: &str, table: &RawTable, next: Option<&RawTable>) {
    for look in 0..2 {
        for (at, &(wide, high, expanded)) in SIZES.iter().enumerate() {
            let head = Head { title: title.to_owned(), measure: None, icon: Some(Art::new("icon:table", "table")), pane: false };
            stage.begin(&format!("{name}/{look}{at}"), look, (wide, high), &head, Vec::new(), Vec::new());
            if !stage.show(table.clone(), next.cloned()) {
                return;
            }
            if expanded {
                stage.resize((wide, high), true);
            }
            stage.build(false);
            for (dt, fraction) in [(0.016, 0.0), (0.05, 0.4), (0.3, 0.9)] {
                stage.beat(Beat { dt, fraction, interval: 0.5, playing: true, reduced: false, reset: fraction == 0.0, fades: true });
            }
            let mut hand = Hand { last: Point::new(0.0, 0.0), now: 0, focused: false };
            for _ in 0..3 {
                some_acts(d, stage, &mut hand);
                let beat = a_beat(d, false);
                stage.beat(beat);
            }
            if let Some(next) = next {
                stage.show(next.clone(), None);
                stage.build(true);
                for dt in [0.05, 0.3, 1.0] {
                    stage.beat(Beat { dt, fraction: 0.5, interval: 0.5, playing: true, reduced: false, reset: false, fades: true });
                }
            }
        }
    }
}

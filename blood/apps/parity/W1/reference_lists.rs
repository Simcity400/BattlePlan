use crate::fit::a_name;
use crate::marks::{Look, a_box, all_looks, an_art, begun, cx, rect_text, sheet};
use crate::p::{Draws, p};
use scene_marks::{Key, Point, Rect, Transform, Tween};
use scene_style::{Easing, Motion};
use std::fmt::Write as _;
use std::sync::Arc;
use widget_core::body::{Action, Pick, PickRow, Set};
use widget_core::list::{self, ListEvent, ListRules, ListState, Rail, Rows, Scroll, SmoothScroll, Track};
use widget_core::states::{Lit, picker::Picker};
use widget_core::out::{AxisKey, TickLabel, Ticks};
use widget_core::project::{Domain, Fade, Leader, Projection, Stack, StackItem, Window, capacity, separate_labels};
use widget_core::{Button, Hit, Input, Mods, Nav, Step};

const PART: u64 = 10_000;
const BESIDE: u64 = 2_000;
struct Flat {
    keys: Vec<u64>,
    spans: Vec<(f32, f32)>,
    headings: Vec<usize>,
    names: Vec<String>,
    extent: f32,
    viewport: f32,
}
impl Rows<u64> for Flat {
    fn len(&self) -> usize {
        self.keys.len()
    }
    fn target(&self, index: usize) -> u64 {
        self.keys[index]
    }
    fn position(&self, target: &u64) -> Option<usize> {
        if *target == BESIDE {
            return (!self.keys.is_empty()).then_some(0);
        }
        self.keys.iter().position(|key| *key == *target % PART)
    }
    fn span(&self, index: usize) -> (f32, f32) {
        self.spans[index]
    }
    fn name(&self, index: usize) -> &str {
        &self.names[index]
    }
    fn viewport(&self) -> f32 {
        self.viewport
    }
    fn extent(&self) -> f32 {
        self.extent
    }
    fn is_heading(&self, index: usize) -> bool {
        self.headings.contains(&index)
    }
}

const HEIGHTS: [f32; 7] = [18.0, 22.5, 24.0, 40.0, 7.25, 0.0, 130.0];
fn some_rows(d: &mut Draws) -> (Vec<(f32, f32)>, f32) {
    let (mut rows, mut y) = (Vec::new(), 0.0);
    for _ in 0..d.below(14) {
        let h = HEIGHTS[d.below(7) as usize];
        let cells = if d.one_in(5) { 1 + d.below(3) } else { 1 };
        for _ in 0..cells {
            rows.push((y, h));
        }
        y += h;
    }
    (rows, y)
}
fn a_place(d: &mut Draws) -> f32 {
    if d.one_in(30) { f32::NAN } else { d.below(1600) as f32 / 4.0 - 20.0 }
}
fn a_point(d: &mut Draws) -> Point {
    let x = d.below(800) as f32 / 4.0;
    Point::new(x, d.below(800) as f32 / 4.0)
}
fn whole(d: &mut Draws, most: u64) -> i32 {
    d.below(most + most + 1) as i32 - most as i32
}
fn pairs(rows: &[(f32, f32)]) -> String {
    rows.iter().map(|(a, b)| format!("{},{}", p(a), p(b))).collect::<Vec<_>>().join(" ")
}
fn track_text<B: Fn(f32) -> (f32, f32)>(d: &mut Draws, track: &Track<B>) -> String {
    let y = a_place(d);
    let (most, rows, pages) = (d.below(12) as f32, whole(d, 4), whole(d, 3));
    let span = (d.below(900) as f32 / 4.0, d.below(160) as f32 / 2.0);
    let edge = track.nearest(y);
    format!(
        "{} {} {} {} {} {} {} {} {}",
        p(&track.end()),
        p(&track.clamp(y)),
        p(&edge),
        p(&track.fit(edge)),
        p(&track.window(y)),
        p(&track.tighten(edge, most)),
        p(&track.step(y, rows)),
        p(&track.page(y, pages)),
        p(&track.reveal(y, span))
    )
}
fn rail_text(d: &mut Draws, rail: Option<Rail>) -> String {
    let (from, to) = (a_point(d), a_point(d));
    rail.map_or("-".to_owned(), |rail| format!("{} {} {} {} {}", rect_text(rail.track), rect_text(rail.thumb), rail.across, rect_text(rail.hit(3.5)), p(&rail.grab(from).offset(to))))
}
pub fn tracks(d: &mut Draws, out: &mut String) {
    let looks = all_looks();
    for _ in 0..12000 {
        let Look { styles, .. } = &looks[d.below(2) as usize];
        let (rows, end) = some_rows(d);
        let extent = if d.one_in(6) { end + d.below(30) as f32 / 4.0 } else { end };
        let viewport = if d.one_in(40) { f32::NAN } else { d.below(1000) as f32 / 4.0 };
        writeln!(out, "track {}", track_text(d, &list::spans(&rows, extent, viewport))).unwrap();
        let pitch = [18.0, 22.5, 0.0, 41.25][d.below(4) as usize];
        writeln!(out, "even {}", track_text(d, &list::pitch(pitch, extent, viewport))).unwrap();
        let mut stacked: Vec<(f32, f32)> = rows.iter().map(|(y, h)| (y + 3.3, h - 0.4)).collect();
        let (high, trim) = list::stack(&mut stacked, extent, viewport, d.below(9) as f32);
        writeln!(out, "stack {} {} {}", p(&high), p(&trim), pairs(&stacked)).unwrap();
        let area = a_box(d);
        let (offset, over) = (d.below(400) as f32 / 4.0, d.below(500) as f32 - 60.0);
        let down = Rail::down(area, offset, over, &styles.frame);
        writeln!(out, "down {}", rail_text(d, down)).unwrap();
        let across = Rail::across(area, offset, over, &styles.frame);
        writeln!(out, "across {}", rail_text(d, across)).unwrap();
        let inside = Rail::inset_down(area, offset, over + 90.0, styles);
        writeln!(out, "inside {}", rail_text(d, inside)).unwrap();
        if !rows.is_empty() {
            let n = rows.len() as u64;
            let row = d.below(n) as usize;
            let from = d.below(n + 1) as usize;
            let seen = from..(from + d.below(5) as usize).min(rows.len());
            let held = list::kept_in_sight(row, 20.0, seen, |i| rows[i], (offset, 60.0));
            let beside = list::beside_held(held.map(|(_, y)| (y, 20.0)), (offset, offset + 60.0));
            writeln!(out, "held {} {}", p(&held.map(|(at, y)| (at as u64, y))), p(&beside)).unwrap();
        }
    }
}

pub fn scrolls(d: &mut Draws, out: &mut String) {
    let motion = Motion { duration_ms: 180, easing: Easing::Spring };
    for _ in 0..5000 {
        let (rows, extent) = some_rows(d);
        let viewport = 20.0 + d.below(400) as f32 / 4.0;
        let track = list::spans(&rows, extent, viewport);
        let mut scroll = Scroll::new(d.below(400) as f32 / 4.0);
        let mut page = SmoothScroll::new(d.below(200) as f32);
        for _ in 0..12 {
            let by = d.below(400) as f32 / 4.0 - 50.0;
            let dt = [0.0, 0.004, 0.0166, 0.2][d.below(4) as usize];
            let reduced = d.one_in(6);
            let moved = match d.below(8) {
                0 => { scroll.glide(by + 40.0); false }
                1 => { scroll.free(by, &track); false }
                2 => { scroll.shift(by); false }
                3 => { scroll.snap(); false }
                4 => { scroll = scroll.settled(&track); false }
                5 => scroll.follow(by + 40.0, by + 44.0),
                _ => scroll.tick(dt, motion, 0.15, reduced),
            };
            writeln!(out, "scroll {moved} {} {} {}", p(&scroll.at()), p(&scroll.target()), p(&scroll.due(0.15))).unwrap();
            let max = d.below(400) as f32 - 20.0;
            let moved = match d.below(8) {
                0 => { page.jump(by + 40.0, max); false }
                1 => { page.clamp(max); false }
                2 => { page.add_direct(if d.one_in(9) { f32::NAN } else { by }, max); false }
                3 | 4 => { page.add_smooth(by, max); false }
                _ => page.tick(dt, max, reduced, 0.25),
            };
            writeln!(out, "page {moved} {} {} {}", p(&page.current), p(&page.target), page.moving()).unwrap();
        }
    }
}

fn some_list(d: &mut Draws) -> Flat {
    let (spans, extent) = some_rows(d);
    let shift = d.below(4);
    let keys: Vec<u64> = (0..spans.len() as u64).map(|n| n * 7 % 97 + shift).collect();
    let headings: Vec<usize> = (0..spans.len()).filter(|_| d.one_in(5)).collect();
    let names: Vec<String> = spans.iter().map(|_| a_name(d)).collect();
    let rows = spans.len() as u64;
    let viewport = if rows > 0 && d.one_in(4) {
        let last = spans[d.below(rows) as usize];
        last.0 + last.1
    } else {
        20.0 + d.below(400) as f32 / 4.0
    };
    Flat { keys, spans, headings, names, extent, viewport }
}
fn a_nav(d: &mut Draws) -> Nav {
    match d.below(16) {
        0 | 1 => Nav::Up,
        2 | 3 => Nav::Down,
        4 => Nav::Left,
        5 => Nav::Home,
        6 => Nav::End,
        7 => Nav::PageUp,
        8 => Nav::PageDown,
        9 => Nav::Activate,
        10 => Nav::Menu,
        11 => Nav::Escape,
        _ => Nav::Char(['h', '1', 'S', ' ', 'a', '\n', 'Ü', 'o'][d.below(8) as usize]),
    }
}
fn over(d: &mut Draws, rows: &Flat) -> Option<Hit<u64>> {
    d.maybe(|d| {
        let target = if d.one_in(8) || rows.keys.is_empty() { 1000 } else { rows.keys[d.below(rows.keys.len() as u64) as usize] };
        let target = match d.below(6) {
            0 | 1 => target + PART,
            2 => BESIDE,
            _ => target,
        };
        Hit { target, rect: Rect::default(), local: Point::new(0.0, 0.0) }
    })
}
pub fn lists(d: &mut Draws, out: &mut String) {
    let looks = all_looks();
    for _ in 0..6000 {
        let look = &looks[d.below(2) as usize];
        let rules = ListRules { click_slop: look.styles.frame.click_slop, typeahead_ms: u64::from(look.styles.frame.typeahead_reset_ms) };
        let mut rows = some_list(d);
        let mut state: ListState<u64> = ListState::default();
        let mut now = 1000;
        let mut typed: Vec<char> = Vec::new();
        for _ in 0..16 {
            if typed.is_empty() && d.one_in(5) {
                typed = ["oh", "os", "s1", "ni", "os"][d.below(5) as usize].chars().collect();
            }
            now += if typed.is_empty() { d.below(900) } else { 50 };
            if d.one_in(9) {
                rows = some_list(d);
                state = state.settled(&rows);
                writeln!(out, "rows {}", rows.keys.len()).unwrap();
            }
            if d.one_in(7) {
                state.scroll.snap();
            }
            let at = if d.one_in(3) { a_point(d) } else { Point::new(4.0, 5.0) };
            let button = if d.one_in(5) { Button::Secondary } else { Button::Primary };
            let input = if let Some(letter) = typed.pop() { Input::Key { nav: Nav::Char(letter), mods: Mods::default(), time_ms: now } } else { match d.below(12) {
                0 => Input::Move { at, over: over(d, &rows) },
                1 => Input::Leave,
                2 | 3 => Input::Press { at, over: over(d, &rows), button },
                4 | 5 => Input::Release { at, over: over(d, &rows), button },
                6 => Input::Wheel { at, delta: Point::new(0.0, d.below(80) as f32 / 2.0 - 20.0), step: Step::Free },
                7 => Input::Wheel { at, delta: Point::new(0.0, 0.0), step: if d.one_in(3) { Step::Pages(whole(d, 2)) } else { Step::Notches(whole(d, 3)) } },
                8 => Input::Focus { on: d.one_in(2) },
                _ => {
                    let nav = a_nav(d);
                    let mods = Mods { shift: false, ctrl: d.one_in(12), alt: d.one_in(12) };
                    Input::Key { nav, mods, time_ms: now }
                }
            } };
            let (next, events) = state.reduce(&input, &rows, &rules);
            let said: Vec<String> = events.iter().map(|event| match event { ListEvent::Activate(key) => format!("!{key}"), ListEvent::Menu => "menu".to_owned() }).collect();
            writeln!(out, "list {} {} {} {} {} {} {} {} {} {}", p(&next.hover), p(&next.focus), next.keyboard, next.focused, p(&next.scroll.at()), p(&next.scroll.target()), p(&next.pointed(&rows)), next.draws_as(&state), next.same_but_scroll(&state), said.join(" ")).unwrap();
            state = next;
        }
    }
}

pub fn choice_marks(d: &mut Draws, out: &mut String) {
    let looks = all_looks();
    for _ in 0..4000 {
        let cx = cx(&looks[d.below(2) as usize]);
        let rows: Vec<PickRow> = d.many(9, |d| {
            let pick = crate::body::pick(d);
            let first = d.maybe(an_art);
            let flags = [first, d.maybe(an_art)];
            PickRow { pick, flags, detail: Arc::from(a_name(d)), active: d.one_in(4) }
        });
        let rows: Arc<[PickRow]> = rows.into_iter().enumerate().map(|(i, row)| PickRow { pick: Pick { set: Set::Choice(Arc::from(format!("c{i}"))), ..row.pick }, ..row }).collect();
        let (x, y) = (d.below(40) as f32 / 4.0, d.below(100) as f32 / 4.0);
        let body = Rect::from_size(x, y, d.below(700) as f32, d.below(400) as f32);
        let mut picker = Picker::default();
        picker.list.scroll = Scroll::new(d.below(300) as f32);
        picker.list.keyboard = d.one_in(2);
        let mut made = begun(d);
        if made.b.slot_transform(scene_marks::Key::of("body")).is_none() {
            made.begin_body(1.0);
        }
        if !rows.is_empty() {
            let n = rows.len() as u64;
            picker.list.focus = d.maybe(|d| rows[d.below(n) as usize].pick.set.clone());
            made.lit = d.maybe(|d| Lit { action: Action::Pick(rows[d.below(n) as usize].pick.clone()), pressed: false });
        }
        if d.one_in(2) {
            made.rail_edge = Some((x + d.below(700) as f32, 760.0));
        }
        picker.marks(&rows, body, &cx, &mut made);
        let wheels = picker.wheels(Point::new(x + 30.0, y + 60.0));
        let tip = picker.tip.as_ref().map_or("-".to_owned(), |tip| format!("{} {} {}", tip.title, p(&tip.sub), rect_text(tip.anchor)));
        writeln!(out, "choices {} {wheels} {} {tip}", rows.len(), made.rails.iter().map(|rail| rect_text(rail.track)).collect::<Vec<_>>().join(" ")).unwrap();
        sheet(out, made);
    }
}

fn a_length(d: &mut Draws) -> f32 {
    d.below(4000) as f32 / 8.0 - 100.0
}
fn a_pair(d: &mut Draws) -> (f32, f32) {
    let a = a_length(d);
    (a, if d.one_in(12) { a } else { a + d.below(4000) as f32 / 8.0 })
}
fn spot(d: &mut Draws) -> Point {
    let x = a_length(d);
    Point::new(x, a_length(d))
}
fn moved(t: Transform) -> String {
    format!("{} {} {} {} {}", p(&t.translate.x), p(&t.translate.y), p(&t.scale.x), p(&t.scale.y), p(&t.opacity))
}
pub fn projections(d: &mut Draws, out: &mut String) {
    let axis = AxisKey(Key(5));
    for _ in 0..20000 {
        let fraction = [0.0, 0.25, 0.7, 1.0][d.below(4) as usize];
        let target = a_pair(d);
        let from = a_pair(d);
        let domain = Domain { key: axis, target, data: Tween { from, to: a_pair(d) } };
        writeln!(out, "domain {} {}", p(&domain.data_at(fraction)), p(&domain.shown_at_rest())).unwrap();
        let x = d.maybe(|d| {
            let px = a_pair(d);
            let from = a_pair(d);
            let to = a_pair(d);
            Window { px, data: Tween { from, to }, origin: if d.one_in(2) { 0.0 } else { from.0 } }
        });
        let y = d.maybe(|d| (axis, a_pair(d)));
        let point = d.maybe(|d| {
            let from = spot(d);
            Tween { from, to: spot(d) }
        });
        let fade = d.maybe(|d| {
            let at = spot(d);
            let (x, y) = (a_pair(d), a_pair(d));
            let px = d.below(4) as f32 * 6.0;
            let top = d.one_in(2);
            Fade { at, band: Rect::new(x.0, y.0, x.1, y.1), px, top, sides: d.one_in(2) }
        });
        let projection = Projection { key: Key(1), x, y, point, fade, opacity: 0.8 };
        let shown = d.maybe(|_| domain.data_at(fraction));
        writeln!(out, "project {}", moved(projection.transform(fraction, shown))).unwrap();
        let px = a_pair(d);
        let lane = a_pair(d);
        let gap = d.below(8) as f32 / 2.0;
        let items: Vec<StackItem> = d.many(6, |d| {
            let from = a_length(d);
            let anchor = Tween { from, to: a_length(d) };
            let height = 6.0 + d.below(40) as f32 / 2.0;
            let anchor = if d.one_in(3) { Tween { from: 8.0, to: 9.0 } } else { anchor };
            StackItem { key: Key(1), x: 0.0, anchor, height, leader: None, tie: d.one_in(2).then(|| d.below(2)) }
        });
        let before: Vec<Option<f32>> = if d.one_in(2) { items.iter().map(|_| d.maybe(a_length)).collect() } else { Vec::new() };
        let heights: Vec<f32> = items.iter().map(|item| item.height).collect();
        let stack = Stack { axis, px, lane, gap, opacity: 1.0, glide: false, items };
        let wanted = stack.wanted(fraction, target);
        let placed = stack.placed_after(&wanted, &before);
        let mut again: Vec<f32> = placed.iter().map(|y| y * 0.5).collect();
        stack.kept_apart(&mut again, &placed);
        let mut alone = wanted.clone();
        separate_labels(&mut alone, &heights, lane, gap);
        writeln!(out, "stack {} {} {} {} {}", p(&wanted), p(&placed), p(&again), p(&alone), capacity(lane, 6.0, gap)).unwrap();
        let leader = Leader { key: Key(2), x: 4.0, min: 6.0 };
        writeln!(out, "leader {}", moved(leader.transform(px.0, px.0 + d.below(30) as f32 - 15.0, 0.5))).unwrap();
        let labels: Vec<TickLabel> = d.many(8, |d| {
            let at = d.below(900) as f32 / 4.0 - 10.0;
            TickLabel { key: Key(3), at, width: 4.0 + d.below(60) as f32 }
        });
        let ticks = Ticks { axis, origin: a_length(d), sign: if d.one_in(2) { 1.0 } else { -1.0 }, gap, reach: d.below(20) as f32 - 5.0, labels, opacity: 1.0 };
        let scale = d.below(30) as f32 / 8.0;
        writeln!(out, "labels {}", p(&ticks.placed(scale, d.below(300) as f32))).unwrap();
    }
}

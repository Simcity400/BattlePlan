use crate::fit::Ruled;
use crate::given::Given;
use crate::marks::{CAME, CHANGED, Pictures, rect_text};
use crate::p::{Draws, p};
use scene_marks::record::{Record, SlotRecord};
use scene_marks::{Fades, Point};
use std::fmt::Write as _;
use std::sync::atomic::Ordering;
use widget_core::body::{Body, Subject};
use widget_core::natural::{Plate, Room};
use widget_core::panel::PanelView;
use widget_core::tooltip::TipValue;
use widget_core::{Button, Clock, Ctx, Family, FrameContent, Intent, Mods, Nav, Panel, Step, Tooltip, Valid};

pub trait Made: Family {
    const PLAYS: bool = false;
    fn put(model: &Self::Model, given: &mut Given);
    fn page(_: &mut Draws, _: &mut Given, _: &mut Panel<Self>) where Self: Sized {}
}
fn part_name(part: &str) -> String {
    if part.starts_with("Other {") || part.starts_with("Unaccounted(") || part.starts_with('~') { "~".to_owned() } else { part.to_owned() }
}
pub fn tip_text(tip: Option<Tooltip>) -> String {
    let Some(t) = tip else { return "-".to_owned() };
    let mut out = format!("{} | {} {} {} {} {} {} {}", t.title.replace('\n', "\\n"), p(&t.sub), p(&t.hour), rect_text(t.anchor), p(&t.art.map(|a| a.handle.to_string())), p(&t.pair_art.map(|a| a.handle.to_string())), t.title_seen, t.hour_seen);
    write!(out, " {} {} {}", t.click.map_or("-".to_owned(), |c| format!("{c:?}")), t.hole.map_or("-".to_owned(), rect_text), t.label.map_or("-".to_owned(), rect_text)).unwrap();
    for r in t.rows {
        let said = match &r.value {
            TipValue::Figure(x) => format!("f {x}"),
            TipValue::WithCount { count, figure } => format!("c {count} {figure}"),
            TipValue::NotRecorded => "nr".to_owned(),
            TipValue::NotApplicable => "na".to_owned(),
            TipValue::Pending => "pe".to_owned(),
            TipValue::Text(x) => format!("t {}", x.replace('\n', "\\n")),
            TipValue::List(x) => format!("l {}", x.words()),
            TipValue::Pair(x) => format!("p {}", x.words()),
            TipValue::Comparison { heads, values, tones } => format!("v {} {} {} {} {:?} {:?}", heads[0], heads[1], values[0], values[1], tones[0], tones[1]),
        };
        let swatch = r.swatch.map(|s| match s {
            widget_core::paint::Swatch::Paint(paint, pattern) => format!("{} {pattern:?}", match paint { widget_core::model::Paint::Recorded(c) => format!("R{}", c.0), widget_core::model::Paint::Series(n) => format!("S{n}"), _ => "role".to_owned() }),
            widget_core::paint::Swatch::Legend(c, pattern) => format!("L{} {pattern:?}", c.0),
        });
        let of = r.of.as_ref().map(|of| format!("{} {}", of.field, of.part.as_deref().map_or("-".to_owned(), part_name)));
        write!(out, "\n  r {} | {said} | {} {:?} {} {} {} {} {} {} {}", r.label.replace('\n', "\\n"), p(&swatch), r.tone, r.indent, r.divider, r.strong, r.seen, p(&r.art.map(|a| a.handle.to_string())), p(&of), p(&r.aside.map(|a| a.1))).unwrap();
        write!(out, " {} {} {} {}", p(&r.hour), p(&r.label_icon.map(|a| a.handle.to_string())), r.cells.join(";"), r.mix.len()).unwrap();
    }
    out
}
struct Seen {
    clips: Vec<scene_marks::Rect>,
}
fn see<F: Family>(panel: &mut Panel<F>, seen: &mut Seen, out: &mut String) {
    let foot = panel.foot();
    let scope = foot.scope.as_ref().map_or("-".to_owned(), |scope| scope.text());
    writeln!(out, " foot {scope} | {} {} | {}", p(&foot.all.map(|n| n as u64)), p(&foot.total.as_ref().map(|t| t.printed())), p(&panel.hour())).unwrap();
    let mut refused: Vec<&str> = panel.drawn_view().into_iter().flat_map(|own| own.refused.iter().map(|x| x.0)).collect();
    refused.sort_unstable();
    writeln!(out, " view {} {} | {} | {}", panel.drawn_view().and_then(|own| own.view).unwrap_or("-"), p(&panel.drawn_view().and_then(|own| own.shown)), refused.join(","), p(&panel.rows_in())).unwrap();
    writeln!(out, " way {} | {}", panel.drilled().map_or("-".to_owned(), |own| format!("{} {}", own.1, p(&own.0))), panel.held_options().iter().map(|own| own.option.to_string()).collect::<Vec<_>>().join(",")).unwrap();
    for own in panel.drawn() {
        writeln!(out, " d {} {} {:?}", own.subject, own.fact, own.shown).unwrap();
    }
    writeln!(out, " tip {}", tip_text(panel.tooltip())).unwrap();
    let scene = panel.scene_mut();
    if let Some(now) = scene.patch().clips {
        seen.clips = now;
    }
    writeln!(out, " c {}", seen.clips.iter().map(|&clip| rect_text(clip)).collect::<Vec<_>>().join(" ")).unwrap();
    let mut keys: Vec<u64> = scene.hit_keys().map(|key| key.0).collect();
    keys.sort_unstable();
    keys.dedup();
    writeln!(out, " k {} {}", keys.len(), keys.iter().fold(0u64, |a, b| a.wrapping_mul(31).wrapping_add(*b))).unwrap();
    for (m, s) in scene.draw_iter() {
        let mut sum = 0xcbf2_9ce4_8422_2325u64;
        for &word in bytemuck::cast_slice::<Record, u32>(&[m]).iter().chain(bytemuck::cast_slice::<SlotRecord, u32>(&[s])) {
            sum = (sum ^ u64::from(word)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        writeln!(out, " m {} {} {} {} {} {:x} {} {} {} {} {} {sum:x}", m.kind, p(&m.a[0]), p(&m.a[1]), p(&m.a[2]), p(&m.a[3]), m.color, p(&s.translate[0]), p(&s.translate[1]), p(&s.scale[0]), p(&s.scale[1]), p(&s.opacity)).unwrap();
    }
    for n in scene.semantics() {
        writeln!(out, " n {} {:?} {} {} {} {} {} {}", n.key.0, n.role, rect_text(n.bounds), p(&n.name), p(&n.label), p(&n.value.map(|v| (v.printed, v.spoken))), p(&n.hour), p(&n.pressed)).unwrap();
    }
    writeln!(out, " s {} {}", scene.mark_count(), scene.faults()).unwrap();
}
fn intent_text(intent: &Intent) -> String {
    match intent {
        Intent::Control(control) => format!("{control:?}"),
        Intent::State(action) => format!("do {}", action.label()),
        Intent::IconMenu { .. } => "icon".to_owned(),
        Intent::Copy { text } => format!("copy {text}"),
        Intent::Announce(text) => format!("say {text}"),
        Intent::Drill(into) => format!("drill {} {} {}", into.ids.join(","), into.name, into.title),
        Intent::Rows { option, keys } => format!("rows {option} {}", keys.join(",")),
        Intent::OpenDetail(open) => {
            let said = format!("{open:?}");
            let words: Vec<&str> = said.split('"').collect();
            format!("open {} {}", words[1], words[3])
        }
        Intent::Collect { into, option, key } => format!("collect {into} {option} {key}"),
        Intent::ChooseColumns => "columns".to_owned(),
    }
}
/// One frame as the app goes through it: a build where one is due, then the step, and only then the picture is handed on.
fn go_on<F: Made>(d: &mut Draws, given: &mut Given, out: &mut String, (panel, seen): (&mut Panel<F>, &mut Seen), cx: &Ctx<'_>, (is_first, playing): (bool, bool)) {
    let clock = Clock {
        dt: [0.0, 0.016, 0.05, 0.3, 1.0][d.below(5) as usize],
        fraction: [0.0, 0.3, 0.8, 1.0][d.below(4) as usize],
        interval: [0.05, 0.5, 2.0, f32::INFINITY][d.below(4) as usize],
        playing: playing != d.one_in(9),
        reduced: d.one_in(10),
        reset: is_first || d.one_in(40),
    };
    given.word("pose");
    given.float(clock.dt);
    given.float(clock.fraction);
    given.float(clock.interval);
    given.flag(clock.playing);
    given.flag(clock.reduced);
    given.flag(clock.reset);
    if panel.needs_rebuild(cx) {
        let _ = panel.rebuild(cx, Fades { enter: 0.1, exit: 0.12 });
    }
    let _ = panel.pose(cx, &clock);
    writeln!(out, "frame {}", p(&panel.wakes())).unwrap();
    see(panel, seen, out);
}
pub static WALKS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub static DRAGS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const AREAS: [(f32, f32); 4] = [(800.0, 500.0), (1100.0, 700.0), (1700.0, 950.0), (2600.0, 1300.0)];
const NAVS: [Nav; 14] = [Nav::Activate, Nav::Down, Nav::Down, Nav::Down, Nav::PageDown, Nav::End, Nav::Up, Nav::Home, Nav::Right, Nav::Left, Nav::Escape, Nav::Char('s'), Nav::Menu, Nav::Right];

#[derive(Clone, Copy)]
pub struct Start {
    pub look: usize,
    pub size: (f32, f32),
    pub steps: u64,
}
pub fn drive<F: Made>(d: &mut Draws, given: &mut Given, out: &mut String, start: Option<Start>, mut model: impl FnMut(&mut Draws, i32, bool) -> (F::Model, Option<F::Model>))
where
    F::Model: Clone,
{
    let looks = crate::fit::looks();
    CAME.store(0, Ordering::Relaxed);
    CHANGED.store(0, Ordering::Relaxed);
    let (mut look, mut revision) = (d.below(2) as usize, 0);
    let mut hour = d.hour();
    let a_tile = |d: &mut Draws| (120.0 + d.below(700) as f32, 70.0 + d.below(450) as f32);
    let mut size = a_tile(d);
    if let Some(own) = start { (look, size) = (own.look, own.size); }
    let frame = FrameContent { title: "Title".to_owned(), ..Default::default() };
    let mut panel = Panel::<F>::new(frame, Subject { subject: "x".to_owned(), things: "y".to_owned(), loading_label: None, pinned: false }, size);
    panel.set_body(Body::Picture);
    let mut seen = Seen { clips: Vec::new() };
    given.int(look as u32);
    given.float(size.0);
    given.float(size.1);
    let offers = d.one_in(3);
    given.flag(offers);
    panel.set_offering(offers);
    let playing = d.one_in(2);
    let mut now = 0u64;
    let mut at = Point::new(0.0, 0.0);
    let steps = start.map_or(4 + d.below(4), |own| own.steps);
    let drags = DRAGS.load(Ordering::Relaxed);
    for step in 0..steps {
        if d.one_in(10) {
            look = 1 - look;
            revision += 1;
            given.word("look");
        }
        if d.one_in(6) {
            CAME.fetch_add(1 + CAME.load(Ordering::Relaxed) % 2, Ordering::Relaxed);
            given.word("came");
        }
        let (tokens, styles) = &looks[look];
        let cx = &Ctx::new(tokens, styles, &Ruled, revision).with_art(&Pictures);
        if d.one_in(5) {
            size = AREAS[d.below(4) as usize];
            let column = panel.plate(Room::of(size, cx.styles)).and_then(Plate::column);
            panel.set_plate(Some(panel.plate(Room::of(size, cx.styles)).unwrap_or(Plate::Whole)));
            panel.resize(size);
            given.word("page");
            given.float(size.0);
            given.float(size.1);
            writeln!(out, "plate {}", p(&column)).unwrap();
        } else if d.one_in(6) {
            size = a_tile(d);
            panel.set_plate(None);
            panel.resize(size);
            given.word("tile");
            given.float(size.0);
            given.float(size.1);
        }
        if step == 0 || start.is_some() || !d.one_in(4) {
            hour += [0, 0, 1, 1, 1, 24, 5000][d.below(7) as usize];
            let (made, next) = model(d, hour, step == 0);
            given.word("model");
            F::put(&made, given);
            given.maybe(next.as_ref(), |g, m| F::put(m, g));
            let _ = panel.set_model(Valid::new(made).unwrap(), next.map(|m| Valid::new(m).unwrap()));
        }
        F::page(d, given, &mut panel);
        if d.one_in(if drags { 3 } else { 9 }) {
            let zoom = [1.0, 0.8, 1.25, 1.5][d.below(4) as usize];
            panel.set_zoom(zoom);
            given.word("zoom");
            given.float(zoom);
        }
        if d.one_in(12) {
            panel.set_names(step % 2 == 0);
            given.word("names");
            given.flag(step % 2 == 0);
        }
        let fades = if d.one_in(3) { Fades::NONE } else { Fades { enter: 0.1, exit: 0.12 } };
        given.word("build");
        given.flag(fades.enter > 0.0);
        if panel.needs_rebuild(cx) {
            let _ = panel.rebuild(cx, fades);
        }
        writeln!(out, "step {step}").unwrap();
        go_on(d, given, out, (&mut panel, &mut seen), cx, (step == 0, playing));
        for _ in 0..if drags { 2 + d.below(5) } else { d.below(5) } {
            let room = panel.picture_rect().unwrap();
            // About as far as a click may go, at every zoom.
            if drags && d.one_in(3) {
                at = Point::new(at.x + d.below(13) as f32 - 6.0, at.y + d.below(13) as f32 - 6.0);
            } else if !d.one_in(4) {
                at = match if drags { [3, 3, 3, 0][d.below(4) as usize] } else { d.below(6) } {
                    0 => Point::new(room.x0 + d.below(size.0 as u64) as f32, room.y0 + d.below(30) as f32),
                    1 => Point::new(room.x1 + cx.styles.frame.rail_gap + 1.0, room.y0 + d.below(size.1 as u64) as f32),
                    2 => Point::new(room.x0 + d.below(size.0 as u64) as f32, room.y1 - d.below(30) as f32),
                    3 => Point::new(room.x0 + d.below(60) as f32, room.y0 + d.below(size.1 as u64) as f32),
                    _ => Point::new(room.x0 + d.below(size.0 as u64) as f32 * 0.9, room.y0 + d.below(size.1 as u64) as f32 * 0.9),
                };
            }
            now += d.below(700);
            let walks = WALKS.load(Ordering::Relaxed);
            let is_back = walks && panel.drill().is_some() && d.one_in(3);
            let what = if drags && !d.one_in(8) { [8, 0, 0, 0, 9, 9, 2, 10][d.below(8) as usize] } else if is_back || walks && d.one_in(3) { 6 } else { d.below(13) };
            given.word("act");
            given.int(what as u32);
            given.float(at.x);
            given.float(at.y);
            given.int(now as u32);
            let done = match what {
                0..=1 => panel.pointer_move(cx, at),
                2 => panel.pointer_leave(cx),
                3..=5 => {
                    let button = if d.one_in(8) { Button::Secondary } else { Button::Primary };
                    given.flag(button == Button::Secondary);
                    let mut done = panel.pointer_move(cx, at);
                    done.extend(panel.press(cx, at, button));
                    done.extend(panel.release(cx, at, button));
                    done
                }
                6 | 7 => {
                    let nav = if is_back { 10 } else if walks && !d.one_in(3) { [1, 8, 8, 8, 9, 9, 5][d.below(7) as usize] } else { d.below(14) as usize };
                    given.int(nav as u32);
                    panel.key(cx, NAVS[nav], Mods::default(), now)
                }
                8 => {
                    let mut done = panel.pointer_move(cx, at);
                    done.extend(panel.press(cx, at, Button::Primary));
                    done
                }
                9 => {
                    let mut done = panel.pointer_move(cx, at);
                    done.extend(panel.release(cx, at, Button::Primary));
                    done
                }
                12 => {
                    let back = d.one_in(5);
                    given.flag(back);
                    let _ = panel.tab(back);
                    Vec::new()
                }
                _ => {
                    let turns = d.below(5) as i32 - 2;
                    let free = d.one_in(2);
                    let far = d.below(120) as f32 - 40.0;
                    let across = if d.one_in(3) { d.below(90) as f32 - 30.0 } else { 0.0 };
                    given.int(turns);
                    given.flag(free);
                    given.float(across);
                    given.float(far);
                    panel.wheel(cx, at, Point::new(across, far), if free { Step::Free } else { Step::Notches(turns) })
                }
            };
            writeln!(out, "did {what} {}", done.iter().map(intent_text).collect::<Vec<_>>().join(";")).unwrap();
        }
        for _ in 0..=d.below(3) {
            go_on(d, given, out, (&mut panel, &mut seen), cx, (false, playing));
        }
    }
    given.word("end");
}

pub fn survivors(count: usize, d: &mut Draws, given: &mut Given, out: &mut String, mut one: impl FnMut(&mut Draws, &mut Given, &mut String)) {
    let (mut number, mut lost) = (0, 0);
    while number < count {
        let (given_len, out_len) = (given.text.len(), out.len());
        writeln!(out, "widget {number}").unwrap();
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| one(d, given, out)));
        if done.is_ok() {
            number += 1;
            continue;
        }
        given.text.truncate(given_len);
        out.truncate(out_len);
        lost += 1;
    }
    println!("{lost} widgets ended in a panic of the Rust app");
}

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

pub struct Around {
    pub withheld: Vec<&'static str>,
    pub history: bool,
    pub start: Option<(usize, (f32, f32), usize)>,
}
pub trait Made: Family {
    fn put(model: &Self::Model, given: &mut Given);
}
pub fn tip_text(tip: Option<Tooltip>) -> String {
    let Some(t) = tip else { return "-".to_owned() };
    let mut out = format!("{} | {} {} {} {} {} {}", t.title.replace('\n', "\\n"), p(&t.sub), p(&t.hour), rect_text(t.anchor), p(&t.art.map(|a| a.handle.to_string())), p(&t.pair_art.map(|a| a.handle.to_string())), t.title_seen);
    write!(out, " {}", t.click.map_or("-".to_owned(), |c| format!("{c:?}"))).unwrap();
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
        let of = r.of.as_ref().map(|of| format!("{} {}", of.field, of.part.as_deref().unwrap_or("-")));
        write!(out, "\n  r {} | {said} | {} {:?} {} {} {} {} {} {} {}", r.label.replace('\n', "\\n"), p(&swatch), r.tone, r.indent, r.divider, r.strong, r.seen, p(&r.art.map(|a| a.handle.to_string())), p(&of), p(&r.aside.map(|a| a.1))).unwrap();
        write!(out, " {} {} {} {}", p(&r.hour), p(&r.pair.map(|x| x.words())), r.cells.join(";"), r.mix.len()).unwrap();
    }
    out
}
struct Seen {
    clips: Vec<scene_marks::Rect>,
}
fn see<F: Family>(panel: &mut Panel<F>, seen: &mut Seen, out: &mut String, is_told: bool) {
    let foot = panel.foot();
    let scope = foot.scope.as_ref().map_or("-".to_owned(), |scope| scope.text());
    writeln!(out, " foot {scope} | {} {} | {} {}", p(&foot.all.map(|n| n as u64)), p(&foot.total.as_ref().map(|t| t.printed())), p(&panel.hour()), p(&panel.drawn_view().and_then(|own| own.shown))).unwrap();
    for own in panel.drawn() {
        writeln!(out, " d {} {} {:?}", own.subject, own.fact, own.shown).unwrap();
    }
    if is_told {
        writeln!(out, " tip {}", tip_text(panel.tooltip())).unwrap();
    }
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
        writeln!(out, " m {} {} {} {:x} {} {} {} {sum:x} {}", m.kind, p(&m.a[0]), p(&m.a[1]), m.color, p(&s.translate[0]), p(&s.translate[1]), p(&s.opacity), m.color2).unwrap();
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
        Intent::Drill(into) => format!("drill {} {} {} {}", into.ids.join(","), into.name, into.title, into.view.as_ref().map_or("-".to_owned(), |v| format!("{} {:?} {:?}", v.view, v.options, v.hour))),
        Intent::Rows { option, keys } => format!("rows {option} {}", keys.join(",")),
        Intent::OpenDetail(open) => {
            let said = format!("{open:?}");
            let words: Vec<&str> = said.split('"').collect();
            format!("open {} {}", words[1], words[3])
        },
        Intent::Collect { into, option, key } => format!("collect {into} {option} {key}"),
        Intent::ChooseColumns => "columns".to_owned(),
    }
}
const AREAS: [(f32, f32); 4] = [(800.0, 500.0), (1100.0, 700.0), (1700.0, 950.0), (2600.0, 1300.0)];
const NAVS: [Nav; 10] = [Nav::Activate, Nav::Down, Nav::Down, Nav::Down, Nav::PageDown, Nav::End, Nav::Up, Nav::Home, Nav::Down, Nav::Char('s')];

pub fn drive<F: Made>(d: &mut Draws, given: &mut Given, out: &mut String, around: &Around, mut model: impl FnMut(&mut Draws, i32, bool) -> (F::Model, Option<F::Model>))
where
    F::Model: Clone,
{
    let looks = crate::fit::looks();
    CAME.store(0, Ordering::Relaxed);
    CHANGED.store(0, Ordering::Relaxed);
    let (mut look, mut revision) = (d.below(2) as usize, 0);
    let mut hour = d.hour();
    let mut size = (180.0 + d.below(620) as f32, 80.0 + d.below(420) as f32);
    if let Some(own) = around.start {
        (look, size) = (own.0, own.1);
    }
    let frame = FrameContent { title: "Title".to_owned(), ..Default::default() };
    let mut panel = Panel::<F>::new(frame, Subject { subject: "x".to_owned(), things: "y".to_owned(), loading_label: None, pinned: false }, size);
    panel.set_body(Body::Picture);
    let mut seen = Seen { clips: Vec::new() };
    given.int(look as u32);
    given.all(around.withheld.iter(), |g, x| g.word(x));
    given.flag(around.history);
    given.float(size.0);
    given.float(size.1);
    let playing = d.one_in(2);
    let mut now = 0u64;
    let steps = around.start.map_or(4 + d.below(3), |own| own.2 as u64);
    for step in 0..steps {
        if d.one_in(10) {
            look = 1 - look;
            revision += 1;
            given.word("look");
        }
        if CAME.load(Ordering::Relaxed) == 0 && d.one_in(6) {
            CAME.fetch_add(1, Ordering::Relaxed);
            given.word("came");
        }
        let (tokens, styles) = &looks[look];
        let cx = &Ctx { withheld: &around.withheld, country_history: around.history.then_some(("over-time", "countries")), ..Ctx::new(tokens, styles, &Ruled, revision).with_art(&Pictures) };
        if d.one_in(6) {
            size = AREAS[d.below(4) as usize];
            let column = panel.plate(Room::of(size, cx.styles)).and_then(Plate::column);
            panel.set_plate(Some(panel.plate(Room::of(size, cx.styles)).unwrap_or(Plate::Whole)));
            panel.resize(size);
            given.word("page");
            given.float(size.0);
            given.float(size.1);
            writeln!(out, "plate {}", p(&column)).unwrap();
        } else if d.one_in(6) {
            size = (180.0 + d.below(620) as f32, 80.0 + d.below(420) as f32);
            panel.set_plate(None);
            panel.resize(size);
            given.word("tile");
            given.float(size.0);
            given.float(size.1);
        }
        if step == 0 || around.start.is_some() || !d.one_in(4) {
            hour += [1, 1, 1, 24, 5000][d.below(5) as usize];
            let (made, next) = model(d, hour, step == 0);
            given.word("model");
            F::put(&made, given);
            given.maybe(next.as_ref(), |g, m| F::put(m, g));
            let _ = panel.set_model(Valid::new(made).unwrap(), next.map(|m| Valid::new(m).unwrap()));
        }
        if d.one_in(8) {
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
        given.flag(playing);
        if panel.needs_rebuild(cx) {
            let _ = panel.rebuild(cx, fades);
            let _ = panel.pose(cx, &Clock { dt: 0.0, fraction: 0.0, interval: 0.5, playing, reduced: false, reset: step == 0 });
        }
        writeln!(out, "step {step}").unwrap();
        see(&mut panel, &mut seen, out, false);
        let mut is_looked = false;
        for _ in 0..d.below(4) {
            let room = panel.picture_rect().unwrap();
            let places: Vec<scene_marks::Rect> = panel.scene_mut().semantics().iter().filter(|n| matches!(n.role, scene_marks::Role::Button | scene_marks::Role::ListItem) && n.bounds.width() > 1.0 && n.bounds.height() > 1.0).map(|n| n.bounds).collect();
            let at = match d.below(9) {
                5.. if !places.is_empty() => {
                    let own = places[d.below(places.len() as u64) as usize];
                    Point::new(f32::midpoint(own.x0, own.x1), f32::midpoint(own.y0, own.y1))
                }
                0 => Point::new(room.x0 + d.below(size.0 as u64) as f32, room.y0 + d.below(30) as f32),
                1 => Point::new(room.x1 + cx.styles.frame.rail_gap + 1.0, room.y0 + d.below(size.1 as u64) as f32),
                _ => Point::new(room.x0 + d.below(size.0 as u64) as f32 * 0.9, room.y0 + d.below(size.1 as u64) as f32 * 0.9),
            };
            now += d.below(700);
            let what = d.below(8);
            given.word("act");
            given.int(what as u32);
            given.float(at.x);
            given.float(at.y);
            given.int(now as u32);
            let done = match what {
                0..=2 => panel.pointer_move(cx, at),
                3 => panel.pointer_leave(cx),
                4 | 5 => {
                    let button = if d.one_in(8) { Button::Secondary } else { Button::Primary };
                    given.flag(button == Button::Secondary);
                    let mut done = panel.pointer_move(cx, at);
                    done.extend(panel.press(cx, at, button));
                    done.extend(panel.release(cx, at, button));
                    done
                }
                6 => {
                    let nav = d.below(10) as usize;
                    given.int(nav as u32);
                    panel.key(cx, NAVS[nav], Mods::default(), now)
                }
                _ => {
                    let turns = d.below(5) as i32 - 2;
                    let free = d.one_in(2);
                    let far = d.below(120) as f32 - 40.0;
                    given.int(turns);
                    given.flag(free);
                    given.float(far);
                    panel.wheel(cx, at, Point::new(0.0, far), if free { Step::Free } else { Step::Notches(turns) })
                }
            };
            writeln!(out, "did {what} {}", done.iter().map(intent_text).collect::<Vec<_>>().join(";")).unwrap();
            if what < 6 || is_looked {
                writeln!(out, " tip {}", tip_text(panel.tooltip())).unwrap();
            }
            is_looked |= what < 6;
        }
        for frame in 0..=d.below(3) {
            let clock = Clock {
                dt: [0.0, 0.016, 0.05, 0.3, 1.0][d.below(5) as usize],
                fraction: [0.0, 0.3, 0.8, 1.0][d.below(4) as usize],
                interval: [0.05, 0.5, 2.0, f32::INFINITY][d.below(4) as usize],
                playing: playing != d.one_in(9),
                reduced: d.one_in(10),
                reset: step == 0 && frame == 0 || d.one_in(40),
            };
            given.word("pose");
            given.float(clock.dt);
            given.float(clock.fraction);
            given.float(clock.interval);
            given.flag(clock.playing);
            given.flag(clock.reduced);
            given.flag(clock.reset);
            let _ = panel.pose(cx, &clock);
            let is_due = panel.needs_rebuild(cx);
            if is_due {
                let _ = panel.rebuild(cx, Fades { enter: 0.1, exit: 0.12 });
                let _ = panel.pose(cx, &Clock { dt: 0.0, reset: false, ..clock });
            }
            writeln!(out, "frame {} {is_due}", p(&panel.due())).unwrap();
            see(&mut panel, &mut seen, out, true);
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

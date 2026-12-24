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

pub enum Next {
    Often,
    Never,
}
pub trait Made: Family {
    type Draft: Clone;
    fn make(d: &mut Draws, hour: i32, number: u64) -> Self::Draft;
    fn go_on(d: &mut Draws, draft: &Self::Draft, more: i32) -> Self::Draft;
    fn hour_of(draft: &Self::Draft) -> i32;
    fn build(draft: &Self::Draft) -> Self::Model;
    fn put(draft: &Self::Draft, model: &Self::Model, given: &mut Given);
    fn wanted(_: &Self::Model, _: &Self::State) -> Option<i32> {
        None
    }
    fn exact(_: &mut Draws, _: &Self::Draft, _: i32, state: &Self::State, _: &mut Given) -> Self::State {
        state.clone()
    }
}
pub fn tip_text(tip: Option<Tooltip>) -> String {
    let Some(t) = tip else { return "-".to_owned() };
    let mut out = format!("{} | {} {} {} {} {} {} {}", t.title.replace('\n', "\\n"), p(&t.sub), p(&t.hour), rect_text(t.anchor), p(&t.art.map(|a| a.handle.to_string())), p(&t.pair_art.map(|a| a.handle.to_string())), t.title_seen, t.hour_seen);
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
        write!(out, " {} {} {}", p(&r.hour), p(&r.label_icon.map(|a| a.handle.to_string())), r.cells.join(";")).unwrap();
    }
    out
}
struct Seen {
    clips: Vec<scene_marks::Rect>,
}
fn see<F: Family>(panel: &mut Panel<F>, seen: &mut Seen, out: &mut String, is_told: bool) {
    let foot = panel.foot();
    let scope = foot.scope.as_ref().map_or("-".to_owned(), |scope| scope.text());
    writeln!(out, " foot {scope} | {} {} | {}", p(&foot.all.map(|n| n as u64)), p(&foot.total.as_ref().map(|t| t.printed())), p(&panel.hour())).unwrap();
    let mut facts: Vec<String> = panel.drawn().into_iter().map(|own| format!(" d {} {} {:?}", own.subject, own.fact, own.shown)).collect();
    facts.sort();
    for own in facts {
        writeln!(out, "{own}").unwrap();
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
        if std::env::var_os("WORDS").is_some() {
            writeln!(out, " w {:x?} {:x?}", bytemuck::cast_slice::<Record, u32>(&[m]), bytemuck::cast_slice::<SlotRecord, u32>(&[s])).unwrap();
        }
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
        Intent::Drill(into) => format!("drill {} {} {} {}", into.ids.join(","), into.name, into.title, into.view.as_ref().map_or("-".to_owned(), |v| format!("{} {:?}", v.view, v.hour))),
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
const AREAS: [(f32, f32); 4] = [(800.0, 500.0), (1100.0, 700.0), (1700.0, 950.0), (2600.0, 1300.0)];
const NAVS: [Nav; 14] = [Nav::Activate, Nav::Left, Nav::Left, Nav::Left, Nav::Right, Nav::Right, Nav::Down, Nav::Up, Nav::Home, Nav::End, Nav::Escape, Nav::PageDown, Nav::PageUp, Nav::Menu];

pub fn drive<F: Made>(d: &mut Draws, given: &mut Given, out: &mut String, next_often: &Next)
where
    F::Model: Clone,
    F::State: Clone,
{
    let looks = crate::fit::looks();
    CAME.store(0, Ordering::Relaxed);
    CHANGED.store(0, Ordering::Relaxed);
    let (mut look, mut revision) = (d.below(2) as usize, 0);
    let mut size = (120.0 + d.below(700) as f32, 60.0 + d.below(460) as f32);
    let frame = FrameContent { title: "Title".to_owned(), ..Default::default() };
    let mut panel = Panel::<F>::new(frame, Subject { subject: "x".to_owned(), things: "y".to_owned(), loading_label: None, pinned: false }, size);
    panel.set_body(Body::Picture);
    let mut seen = Seen { clips: Vec::new() };
    given.int(look as u32);
    given.float(size.0);
    given.float(size.1);
    let playing = d.one_in(2);
    let mut now = 0u64;
    let mut number = 1;
    let hour = d.hour();
    let mut draft = F::make(d, hour, number);
    let steps = 4 + d.below(4);
    let mut at = Point::new(0.0, 0.0);
    for step in 0..steps {
        if d.one_in(10) {
            look = 1 - look;
            revision += 1;
            given.word("look");
        }
        if d.one_in(6) && CAME.load(Ordering::Relaxed) % 2 == 0 {
            CAME.fetch_add(1, Ordering::Relaxed);
            given.word("came");
        }
        let (tokens, styles) = &looks[look];
        let cx = &Ctx::new(tokens, styles, &Ruled, revision).with_art(&Pictures);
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
            size = (120.0 + d.below(700) as f32, 60.0 + d.below(460) as f32);
            panel.set_plate(None);
            panel.resize(size);
            given.word("tile");
            given.float(size.0);
            given.float(size.1);
        }
        if step == 0 || !d.one_in(3) {
            if step > 0 {
                if d.one_in(3) {
                    number += 1;
                    let later = F::hour_of(&draft) + [0, 24, 5000][d.below(3) as usize];
                    draft = F::make(d, later, number);
                } else {
                    let more = [1, 1, 1, 24, 700][d.below(5) as usize];
                    draft = F::go_on(d, &draft, more);
                }
            }
            let model = F::build(&draft);
            given.word("model");
            F::put(&draft, &model, given);
            let next = (matches!(next_often, Next::Often) && d.one_in(2)).then(|| {
                let more = 1 + d.below(3) as i32;
                let next = F::go_on(d, &draft, more);
                let made = F::build(&next);
                (next, made)
            });
            given.maybe(next.as_ref(), |g, (draft, made)| F::put(draft, made, g));
            let _ = panel.set_model(Valid::new(model).unwrap(), next.map(|m| Valid::new(m.1).unwrap()));
        }
        if d.one_in(6) {
            let hour = d.maybe(|d| F::hour_of(&draft) - d.below(2000) as i32);
            panel.set_playback(hour);
            given.word("playback");
            given.maybe(hour, |g, x| g.int(x));
        }
        if d.one_in(10) {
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
        for _ in 0..d.below(5) {
            let room = panel.picture_rect().unwrap();
            if !d.one_in(4) {
                at = match d.below(5) {
                    0 => Point::new(room.x0 + d.below(size.0 as u64) as f32, room.y0 + d.below(30) as f32),
                    1 => Point::new(room.x0 + d.below(size.0 as u64) as f32, room.y1 - d.below(40) as f32),
                    _ => Point::new(room.x0 + d.below(size.0 as u64) as f32 * 0.9, room.y0 + d.below(size.1 as u64) as f32 * 0.9),
                };
            }
            now += d.below(700);
            let what = d.below(12);
            given.word("act");
            given.int(what as u32);
            given.float(at.x);
            given.float(at.y);
            given.int(now as u32);
            if what == 7 || what == 10 {
                writeln!(out, "used {}", panel.wheels(at)).unwrap();
            }
            let done = match what {
                0..=2 | 11 => panel.pointer_move(cx, at),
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
                    let nav = d.below(14) as usize;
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
                _ => {
                    let turns = d.below(5) as i32 - 2;
                    let free = d.one_in(2);
                    let far = d.below(120) as f32 - 60.0;
                    given.int(turns);
                    given.flag(free);
                    given.float(far);
                    panel.wheel(cx, at, Point::new(0.0, far), if free { Step::Free } else { Step::Notches(turns) })
                }
            };
            writeln!(out, "did {what} {}", done.iter().map(intent_text).collect::<Vec<_>>().join(";")).unwrap();
            let wanted = panel.model().and_then(|model| F::wanted(model, panel.state()));
            writeln!(out, " wants {}", p(&wanted)).unwrap();
            if let Some(hour) = wanted
                && d.one_in(2)
            {
                given.word("exact");
                given.int(hour);
                let state = F::exact(d, &draft, hour, &panel.state().clone(), given);
                panel.set_state(state);
            }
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
            if panel.needs_rebuild(cx) {
                let _ = panel.rebuild(cx, Fades { enter: 0.1, exit: 0.12 });
                let _ = panel.pose(cx, &Clock { dt: 0.0, reset: false, ..clock });
            }
            writeln!(out, "frame {}", p(&panel.due())).unwrap();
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

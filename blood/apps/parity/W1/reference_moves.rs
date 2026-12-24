use crate::fit::looks;
use crate::marks::{Pictures, rect_text};
use crate::p::{Draws, p};
use scene_marks::{BandEdges, Color, Fades, Key, Point, Rect, RectStyle, Scene, Stamp, Tween};
use scene_marks::record::SlotRecord;
use scene_style::{Easing, Motion, TypeRole};
use std::fmt::Write as _;
use widget_core::ctx::Ctx;
use widget_core::out::{Axis, AxisKey, Eased, Exit, Leave, Moving, Out, Phases, Pulse, Ranked, Slide, TickLabel, Ticks};
use widget_core::pose::{Clock, Pose};
use widget_core::project::{Domain, Leader, Projection, Stack, StackItem};

struct Row {
    id: u64,
    y: f32,
    value: f32,
    next: f32,
    tie: Option<u64>,
    version: u64,
    enters: bool,
}
struct Plan {
    hour: Option<i32>,
    dim: f32,
    offset: f32,
    rows: Vec<Row>,
    others: Vec<u64>,
    downs: Vec<u64>,
    clips: bool,
    painted: bool,
    ranked: bool,
    target: f32,
    glide: Option<f32>,
    level: Option<u64>,
    partition: Option<u64>,
    ends: [f32; 6],
    labels: Vec<(f32, f32, bool)>,
    stack_glides: bool,
    phased: bool,
    along: bool,
    fits: bool,
}
fn slot(id: u64) -> Key {
    Key::of(("row", id))
}
fn bar(id: u64) -> Key {
    Key::of(("bar", id))
}
fn ease(id: u64) -> Key {
    Key::of(("ease", id))
}
const DOWN: u64 = 500;
const AXIS: AxisKey = AxisKey(Key(100));
const ENDS: AxisKey = AxisKey(Key(101));

fn change(d: &mut Draws, ids: &mut Vec<u64>, last: &mut u64) {
    for _ in 0..d.below(3) {
        let n = ids.len() as u64;
        match d.below(7) {
            0 | 1 if n > 1 => {
                let (a, b) = (d.below(n) as usize, d.below(n) as usize);
                ids.swap(a, b);
            }
            2 if n > 0 => {
                let at = d.below(n) as usize;
                ids.remove(at);
            }
            3 => {
                *last += 1;
                ids.insert(0, *last);
            }
            4 => {
                *last += 1;
                ids.insert(d.below(n + 1) as usize, *last);
            }
            5 if d.one_in(4) => {
                *last += 10;
                *ids = (0..n).map(|k| *last + k).collect();
                *last += n;
            }
            6 if n > 0 => ids.rotate_left(1),
            _ => {}
        }
    }
}
fn a_plan(d: &mut Draws, ids: &[u64], known: &[u64], hour: Option<i32>, kind: u64, ring: bool, parts: bool) -> Plan {
    let offset = [0.0, 0.0, -7.5, 12.0][d.below(4) as usize];
    let pitch = if d.one_in(9) { 26.0 } else { 20.0 };
    let shares_line = d.one_in(12);
    let mut rows = Vec::new();
    for (n, &id) in ids.iter().enumerate() {
        let at = if shares_line { n / 2 } else { n };
        let value = if d.one_in(2) { 40.0 } else { d.below(100) as f32 };
        let next = if d.one_in(2) { value } else { d.below(120) as f32 };
        rows.push(Row { id, y: at as f32 * pitch, value, next, tie: d.one_in(3).then(|| d.below(2)), version: d.below(3), enters: !d.one_in(3) });
    }
    let others = known.iter().copied().filter(|id| !ids.contains(id) && d.one_in(3)).collect();
    let downs = known.iter().copied().filter(|id| !ids.contains(id) && d.one_in(3)).collect();
    let mut ends = [0.0; 6];
    for end in &mut ends {
        *end = d.below(200) as f32;
    }
    let labels = (0..d.below(5)).map(|_| {
        let from = d.below(200) as f32;
        (from, d.below(200) as f32, d.one_in(2))
    });
    let labels = labels.collect();
    Plan {
        hour,
        dim: if d.one_in(6) { 0.4 } else { 1.0 },
        offset,
        rows,
        others,
        downs,
        clips: kind == 0 && d.one_in(6),
        painted: kind == 0 && d.one_in(2),
        ranked: kind == 0 || kind == 1 && d.one_in(2),
        target: 20.0 + d.below(200) as f32,
        glide: d.one_in(8).then(|| 0.1 + d.below(5) as f32 / 10.0),
        level: ring.then(|| d.below(2)),
        partition: parts.then(|| d.below(2)),
        ends,
        labels,
        stack_glides: d.one_in(2),
        phased: d.one_in(3),
        along: d.one_in(2),
        fits: d.one_in(3),
    }
}
fn mark(out: &mut Out<()>, key: Key, colour: u64) {
    out.b.rect(key.child("mark"), Rect::new(0.0, 0.0, 10.0, 8.0), &RectStyle::fill(Color(0xff00_0000 | colour as u32)));
}
fn motion(ms: u32) -> Motion {
    Motion { duration_ms: ms, easing: Easing::None }
}
fn eased(plan: &Plan, row: &Row, turn: f32) -> Eased {
    let (key, within) = (ease(row.id), slot(row.id));
    let (a, b) = (row.value, row.next);
    match row.id % 6 {
        0 => Eased::sector(key, within, (4.0, 9.0), Tween { from: (a / 40.0, a / 40.0 + turn), to: (b / 40.0, b / 40.0 + turn) }),
        1 => Eased::shift(key, within, Tween { from: Point::new(a, 2.0), to: Point::new(b, 3.0) }),
        2 => Eased::flip(key, within, Point::new(5.0, a), if row.version == 0 { -1.0 } else { 1.0 }),
        3 => Eased::shade(key, within, Tween { from: a / 100.0, to: b / 100.0 }),
        4 => Eased::band(key, within, Tween { from: BandEdges { a0: 0.0, a1: a, b0: 1.0, b1: a + 1.0 }, to: BandEdges { a0: 0.0, a1: b, b0: 1.0, b1: b + 1.0 } }),
        _ => Eased::rect(key, within, Tween { from: Rect::new(0.0, 0.0, a, 8.0), to: Rect::new(0.0, 0.0, b, 8.0) }),
    }
    .entering(row.enters.then(|| Rect::new(1.0, 0.0, 2.0, 8.0)))
    .phased(plan.phased.then(|| Phases { via: [3.0, 0.0, 30.0, 8.0], tint: [0.5, 0.25, 0.0], tint_first: row.version == 1, first: motion(40), second: motion(90) }))
}
fn slide(plan: &Plan, n: usize, listed: bool) -> Slide {
    let row = &plan.rows[n];
    let first = plan.rows[0].id;
    let along = (plan.along && row.id != first).then(|| slot(first));
    let leave = (row.version != 2).then(|| Leave {
        x: (!listed).then(|| Exit { member: Key(row.id), to: -30.0, along }),
        y: Some(Exit { member: Key(row.id + if listed { 0 } else { DOWN }), to: 160.0, along }),
        fit: None,
    });
    let to = Rect::new(4.0, row.y, 60.0, row.y + 18.0);
    let from = Rect::new(50.0, 50.0, 54.0, 52.0);
    if listed {
        return Slide { leave, ..Slide::row(slot(row.id), row.y, plan.offset) };
    }
    if plan.fits {
        return Slide { leave: Some(Leave::into_rect(Key(row.id), from, to)), opacity: 0.75, ..Slide::growing(slot(row.id), from, to) };
    }
    Slide { key: slot(row.id), listed, at: Point::new(row.value, row.y), offset: Point::new(plan.offset, 3.0), enter: row.enters.then(|| (Point::new(-20.0, row.y), Point::new(1.0, 0.5))), leave, opacity: 1.0 }
}
fn build(plan: &Plan, kind: u64, cx: &Ctx<'_>, out: &mut Out<()>, said: &mut String) {
    if let Some(hour) = plan.hour {
        out.clock(hour);
    }
    if let Some(glide) = plan.glide {
        out.glide(glide);
    }
    let largest = plan.rows.iter().map(|row| row.value).fold(0.0, f32::max);
    let after = plan.rows.iter().map(|row| row.next).fold(0.0, f32::max);
    out.axis(Axis { key: AXIS, span: 200.0, target: plan.target, data: Tween { from: largest, to: after } });
    if let Some(partition) = plan.partition {
        out.partition(Key(partition));
    }
    if let Some(level) = plan.level {
        let labels = Key::of("labels");
        out.moving(Moving { key: labels, x: 3.0, y: 4.0, offset: 0.0, glide: false, axis: None, opacity: 0.9 });
        mark(out, labels, 0x10_0000);
        let source = (plan.rows.len() > 1).then(|| [ease(plan.rows[0].id), ease(plan.rows[1].id)]);
        out.ring_level(Key(level), source, labels);
    }
    let rows = plan.rows.iter().map(|row| row.id);
    let members = rows.clone().chain(rows.map(|id| id + DOWN)).chain(plan.others.iter().copied()).chain(plan.downs.iter().map(|id| id + DOWN));
    out.members(members.map(Key));
    for (n, row) in plan.rows.iter().enumerate() {
        if plan.clips {
            let (_, clip) = out.row_clips(slot(row.id), Rect::new(0.0, 0.0, 300.0, 120.0), plan.offset + row.y, 20.0, (row.version == 0).then(|| Rect::new(0.0, 4.0, 10.0, 16.0)));
            out.b.set_clip(clip);
        }
        match kind {
            0 | 1 => {
                out.moving(Moving { key: slot(row.id), x: 0.0, y: row.y, offset: plan.offset, glide: true, axis: None, opacity: 1.0 });
            }
            _ => {
                out.slide(slide(plan, n, kind == 2));
            }
        }
        mark(out, slot(row.id), row.id);
        if kind == 0 {
            out.length(bar(row.id), Tween { from: row.value, to: row.next });
            out.moving(Moving { key: bar(row.id), x: 40.0, y: row.y, offset: plan.offset, glide: true, axis: Some((AXIS, if row.id % 2 == 0 { 1.0 } else { -1.0 })), opacity: 0.8 });
            mark(out, bar(row.id), 0x1000 + row.id);
        }
        out.b.set_clip(scene_marks::ClipId::WIDGET);
        let body = Key::of("body");
        out.b.select_slot(body);
        out.group(Key::of(("part", row.id)), Stamp::of(row.version + 10 * (row.value as u64) + 10_000 * (row.next as u64) + u64::from(plan.phased) * 10_000_000 + u64::from(row.enters) * 100_000_000), |out| {
            out.b.select_slot(slot(row.id));
            out.eased(eased(plan, row, 0.5));
            mark(out, ease(row.id), 0x2000 + row.id);
            let inner = Key::of(("inner", row.id));
            out.moving(Moving { key: inner, x: 1.0, y: row.id as f32, offset: 0.0, glide: false, axis: None, opacity: 0.5 });
            mark(out, inner, 0x9000 + row.id);
        });
    }
    if plan.painted {
        let order = out.layered(plan.rows.iter().map(|row| (slot(row.id), row.y)));
        write!(said, " {order:?}").unwrap();
    }
    if plan.ranked {
        for (n, row) in plan.rows.iter().enumerate() {
            let own = Ranked {
                row: slot(row.id),
                with: ((kind == 0).then(|| bar(row.id)), None),
                place: n as u32,
                enter: row.enters.then_some(150.0),
                leave: row.enters.then_some(170.0),
                up: slot(row.id).child("up"),
                down: slot(row.id).child("down"),
                tie: row.tie,
            };
            if kind == 1 && plan.along {
                out.b.slot(own.up, scene_marks::Transform::IDENTITY);
                out.b.slot(own.down, scene_marks::Transform::IDENTITY);
                out.ordered(own);
                continue;
            }
            let slots = out.ranked(own);
            out.b.set_slot(slots.up);
            mark(out, own.up, 0x3000 + row.id);
            out.b.set_slot(slots.down);
            mark(out, own.down, 0x4000 + row.id);
        }
    }
    let e = plan.ends;
    out.domain(Domain { key: ENDS, target: (e[0] - 50.0, e[0] + e[1]), data: Tween { from: (e[2] - 60.0, e[2] + e[3]), to: (e[4] - 60.0, e[4] + e[5]) } });
    out.project(Projection { key: Key::of("line"), x: None, y: Some((ENDS, (200.0, 10.0))), point: Some(Tween { from: Point::new(5.0, e[2]), to: Point::new(6.0, e[4]) }), fade: None, opacity: 0.9 });
    mark(out, Key::of("line"), 0x5000);
    let items = plan.labels.iter().enumerate().map(|(n, &(from, to, tied))| StackItem {
        key: Key::of(("label", n)),
        x: 210.0,
        anchor: Tween { from, to },
        height: 12.0,
        leader: tied.then(|| Leader { key: Key::of(("leader", n)), x: 205.0, min: 3.0 }),
        tie: tied.then_some(7),
    });
    let slots = out.stack(Stack { axis: ENDS, px: (200.0, 10.0), lane: (0.0, 210.0), gap: 2.0, opacity: 0.7, glide: plan.stack_glides, items: items.collect() });
    for (n, own) in slots.into_iter().enumerate() {
        out.b.set_slot(own);
        mark(out, Key::of(("label", n)), 0x6000 + n as u64);
    }
    let ticks = Ticks { axis: AXIS, origin: 0.0, sign: 1.0, gap: 4.0, reach: 10.0, labels: (0..4u64).map(|n| TickLabel { key: Key::of(("tick", n)), at: n as f32 * 40.0, width: 18.0 }).collect(), opacity: 0.6 };
    for (n, own) in out.ticks(ticks, 200.0 / plan.target, plan.target).into_iter().enumerate() {
        out.b.set_slot(own);
        mark(out, Key::of(("tick", n as u64)), 0x7000 + n as u64);
    }
    let pulsing = Key::of("pulse");
    out.pulse(Pulse { key: pulsing, low: 0.2, high: 0.9, period: 1.5, phase: 0.25, only_playing: plan.along });
    mark(out, pulsing, 0x8000);
    out.still();
    let number = cx.shape(&format!("{}", largest as u64), TypeRole::Data, None);
    out.b.text(Key::of("number"), Point::new(3.0, 30.0), &number, Color(0xff00_9000));
}
fn slot_text(s: &SlotRecord) -> String {
    let mut sum = 0xcbf2_9ce4_8422_2325u64;
    for &word in bytemuck::cast_slice::<SlotRecord, u32>(&[*s]) {
        sum = (sum ^ u64::from(word)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{} {} {} {} {} {sum:x}", p(&s.translate[0]), p(&s.translate[1]), p(&s.scale[0]), p(&s.scale[1]), p(&s.opacity))
}
pub fn moves(d: &mut Draws, out: &mut String) {
    let looks = looks();
    use scene_style::RampKind::{Diverging, Sequential};
    writeln!(out, "ramps {} {}", widget_core::paint::ramp_id(Sequential).0, widget_core::paint::ramp_id(Diverging).0).unwrap();
    for (a, b) in [("1.2K", "1.2K"), ("1.2K", "1.3K"), ("", " "), ("Großdeutschland", "Großdeutschland")] {
        writeln!(out, "tie {}", widget_core::pose::tie_of(a) == widget_core::pose::tie_of(b)).unwrap();
    }
    for sheet in 0..700 {
        let (tokens, styles) = &looks[d.below(2) as usize];
        let cx = Ctx::new(tokens, styles, &crate::fit::Ruled, 0).with_art(&Pictures);
        let kind = d.below(4);
        let (ring, parts) = (d.one_in(5), d.one_in(5));
        let has_hour = !d.one_in(12);
        let playing = !d.one_in(3);
        let mut hour = d.hour();
        let mut ids: Vec<u64> = (1..=2 + d.below(6)).collect();
        let mut last = 20;
        let mut known: Vec<u64> = Vec::new();
        let (mut scene, mut made, mut pose) = (Scene::new(), Out::<()>::new(), Pose::new());
        let mut clips: Vec<Rect> = Vec::new();
        writeln!(out, "sheet {sheet} {kind}").unwrap();
        for step in 0..8 {
            hour += [0, 1, 24, 24, 5000][d.below(5) as usize];
            change(d, &mut ids, &mut last);
            for &id in &ids {
                if !known.contains(&id) {
                    known.push(id);
                }
            }
            let plan = a_plan(d, &ids, &known, has_hour.then_some(hour), kind, ring, parts);
            made.begin();
            made.b.bind(&scene);
            made.begin_body(plan.dim);
            made.hold(pose.held());
            let mut said = String::new();
            build(&plan, kind, &cx, &mut made, &mut said);
            writeln!(out, "build {step} {:?}{said}", ids).unwrap();
            scene.reconcile_from(&mut made.b, if d.one_in(4) { Fades::NONE } else { Fades { enter: 0.1, exit: 0.12 } });
            for frame in 0..=d.below(4) {
                let clock = Clock {
                    dt: [0.0, 0.008, 0.016, 0.05, 0.3][d.below(5) as usize],
                    fraction: [0.0, 0.3, 0.8, 1.0][d.below(4) as usize],
                    interval: [0.05, 0.5, 2.0, f32::INFINITY][d.below(4) as usize],
                    playing: playing != d.one_in(9),
                    reduced: d.one_in(40),
                    reset: step == 0 && frame == 0 || d.one_in(40),
                };
                scene.advance(clock.dt);
                pose.pass_text(styles.ranked_row.pass_text_opacity);
                let moved = pose.apply(made.picture(), &clock, tokens, &mut scene);
                let first = slot(ids.first().copied().unwrap_or(0));
                writeln!(
                    out,
                    "frame {moved} {} {} {} {} {} {}",
                    p(&pose.due()),
                    pose.take_reordered(),
                    p(&pose.shown(AXIS)),
                    p(&pose.domain(ENDS)),
                    p(&pose.length(bar(ids.first().copied().unwrap_or(0)))),
                    p(&pose.cue(first).map(|cue| (cue.up, cue.age)))
                )
                .unwrap();
                if let Some(now) = scene.patch().clips {
                    clips = now;
                }
                writeln!(out, " c {}", clips.iter().map(|&clip| rect_text(clip)).collect::<Vec<_>>().join(" ")).unwrap();
                for (m, s) in scene.draw_iter() {
                    writeln!(out, " m {} {:x} {}", m.kind, m.color, slot_text(&s)).unwrap();
                }
                writeln!(out, " s {} {}", scene.mark_count(), scene.faults()).unwrap();
            }
        }
    }
}

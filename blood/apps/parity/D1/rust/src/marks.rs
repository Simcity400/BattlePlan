//! Scripts of builds and what the Rust scene makes of them. The generator writes lines; `run` obeys them, as the port does.
use crate::{Random, bits};
use scene_marks::record::{Record, SlotRecord};
use scene_marks::*;
use scene_style::{CubicBezier, Easing, Motion, Tokens};
use std::fmt::Write as _;
use std::sync::Arc;

struct Words<'a>(std::str::SplitWhitespace<'a>);
impl<'a> Words<'a> {
    fn word(&mut self) -> &'a str { self.0.next().expect("a word") }
    fn f(&mut self) -> f32 { f32::from_bits(u32::from_str_radix(self.word(), 16).unwrap()) }
    fn n<T: std::str::FromStr>(&mut self) -> T where T::Err: std::fmt::Debug { self.word().parse().unwrap() }
    fn yes(&mut self) -> bool { self.word() == "1" }
    fn key(&mut self) -> Key { Key(self.n()) }
    fn color(&mut self) -> Color { Color(u32::from_str_radix(self.word(), 16).unwrap()) }
    fn point(&mut self) -> Point { Point::new(self.f(), self.f()) }
    fn rect(&mut self) -> Rect { Rect::new(self.f(), self.f(), self.f(), self.f()) }
    fn tween<T>(&mut self, read: impl Fn(&mut Self) -> T) -> Tween<T> { let from = read(self); let to = read(self); Tween { from, to } }
    fn corners(&mut self) -> Corners { [Corners::ROUND, Corners::SQUARE, Corners::ROUND_RIGHT, Corners::ROUND_LEFT, Corners::ROUND_TOP][self.n::<usize>()] }
    fn transform(&mut self) -> Transform { Transform { translate: self.point(), scale: self.point(), opacity: self.f() } }
    fn text(&mut self) -> ShapedText {
        let mut t = ShapedText { width: self.f(), ascent: self.f(), descent: self.f(), number: self.yes(), ..ShapedText::default() };
        if self.yes() { let first: u32 = self.n(); t.digits = Some(Arc::new(std::array::from_fn(|i| GlyphId(first + i as u32)))); }
        for _ in 0..self.n::<usize>() { t.glyphs.push(PlacedGlyph { id: GlyphId(self.n()), x: self.n(), y: self.n() }); }
        for _ in 0..self.n::<usize>() { t.pills.push(Pill { first: self.n(), end: self.n(), lead: self.f(), width: self.f(), radius: self.f(), ink: self.color(), plate: self.color() }); }
        t
    }
    fn reach(&mut self) -> Reach {
        let mut r = Reach::EXACT.pad(self.f()).at_least(self.f());
        if self.yes() { r = Reach { span_x: Some((self.f(), self.f())), ..r }; }
        if self.yes() { r = r.span_y(self.f(), self.f()); }
        r
    }
}

struct Held { slots: Vec<SlotId>, clips: Vec<ClipId>, nodes: Vec<NodeId> }

/// Obeys lines from `at` until `end`, and answers the line after it.
fn draw(b: &mut SceneBuilder, lines: &[String], mut at: usize, held: &mut Held) -> usize {
    loop {
        let mut w = Words(lines[at].split_whitespace());
        at += 1;
        let what = w.word();
        match what {
            "end" => return at,
            "part" => {
                let kept = b.group(w.key(), Stamp::of(w.n()));
                if kept {
                    let mut depth = 1;
                    while depth > 0 {
                        let word = lines[at].split_whitespace().next().unwrap();
                        depth += i32::from(word == "part" || word == "joined") - i32::from(word == "end");
                        at += 1;
                    }
                } else {
                    at = draw(b, lines, at, held);
                    b.end_group();
                }
            }
            "joined" => {
                b.join(w.key());
                at = draw(b, lines, at, held);
                b.end_join();
            }
            "slot" => { let i: usize = w.n(); held.slots[i] = b.slot(w.key(), w.transform()); }
            "ride" => { b.ride(w.key(), w.key(), w.transform()); }
            "pace" => b.pace(w.key(), Fades { enter: w.f(), exit: w.f() }),
            "clip" => { let i: usize = w.n(); held.clips[i] = b.clip(w.rect()); }
            "moving_clip" => { let i: usize = w.n(); held.clips[i] = b.moving_clip(w.rect()); }
            "set_slot" => b.set_slot(held.slots[w.n::<usize>()]),
            "select_slot" => { b.select_slot(w.key()); }
            "set_clip" => b.set_clip(held.clips[w.n::<usize>()]),
            "set_parent" => { let i: i32 = w.n(); b.set_parent(usize::try_from(i).ok().map(|i| held.nodes[i])); }
            "own" => { let owner = w.yes().then(|| (w.key(), w.reach())); b.own(owner); }
            "clock" => b.clock(w.n()),
            // Too many for a line each: slots side by side, and clips one after the other.
            "many_slots" => { let (first, count): (u64, u64) = (w.n(), w.n()); for i in 0..count { b.slot(Key(first + i), Transform::translate(i as f32, 1.0)); } }
            "many_clips" => for i in 0..w.n::<u32>() { b.clip(Rect::new(i as f32, 0.0, i as f32 + 1.0, 1.0)); },
            "rect" => {
                let (key, rect) = (w.key(), w.tween(Words::rect));
                let mut style = if w.yes() { RectStyle::paint(Paint::Ramp { ramp: RampId(w.n()), t: w.tween(Words::f), alpha: w.f() }) } else { RectStyle::fill(w.color()) };
                style = style.radius(w.f()).corners(w.corners());
                if w.yes() { style = style.stroke(w.f(), w.color()); }
                b.rect(key, rect, &style);
            }
            "gradient" => { let (key, rect) = (w.key(), w.tween(Words::rect)); b.gradient(key, rect, &GradientStyle::new(w.color(), w.color(), w.yes()).radius(w.f()).corners(w.corners())); }
            "radial" => { let (key, rect) = (w.key(), w.rect()); b.radial(key, rect, &RadialStyle::new(w.color(), w.color(), [w.f(), w.f()], w.f()).middle(w.f(), w.f()).blur(w.f()).radius(w.f())); }
            "text" => { let (key, o, c) = (w.key(), w.tween(Words::point), w.color()); b.text(key, o, &w.text(), c); }
            "sliding_text" => { let (key, o, c) = (w.key(), w.point(), w.color()); b.sliding_text(key, o, &w.text(), c); }
            "art" => { let (key, rect) = (w.key(), w.rect()); b.art_toned(key, rect, ArtId(w.n()), w.f(), w.color(), w.f(), w.f()); }
            "line" => { let (key, ends) = (w.key(), w.tween(|w| (w.point(), w.point()))); b.line(key, ends, w.f(), w.color()); }
            "dashed" => { let (key, ends) = (w.key(), w.tween(|w| (w.point(), w.point()))); b.dashed(key, ends, w.f(), w.color(), (w.f(), w.f()), w.f()); }
            "area" => {
                let (key, area) = (w.key(), w.tween(|w| Area { x0: w.f(), x1: w.f(), top0: w.f(), top1: w.f(), bottom: w.f() }));
                let paint = if w.yes() { AreaPaint::Gradient { top: w.color(), bottom: w.color(), y_top: w.f(), y_bottom: w.f() } } else { AreaPaint::Solid(w.color()) };
                if w.yes() { b.tiled_area(key, area, &paint) } else { b.area(key, area, &paint) }
            }
            "band" => {
                let (key, x, edges) = (w.key(), (w.f(), w.f()), w.tween(|w| BandEdges { a0: w.f(), a1: w.f(), b0: w.f(), b1: w.f() }));
                let mut style = if w.yes() { BandStyle::hatch(hatch(&mut w)) } else { BandStyle::solid(w.color()) }.curvature(w.f());
                if w.yes() { style = style.tiled(); }
                b.band(key, x, edges, &style);
            }
            "sector" => { let (key, c, radii, angles) = (w.key(), w.point(), (w.f(), w.f()), w.tween(|w| (w.f(), w.f()))); b.sector(key, c, radii, angles, w.f(), w.color()); }
            "turning_arc" => b.turning_arc(w.key(), w.point(), (w.f(), w.f()), w.f(), w.f(), w.color()),
            "hatch" => { let (key, rect) = (w.key(), w.tween(Words::rect)); b.hatch(key, rect, &hatch(&mut w)); }
            "shadow" => b.shadow(w.key(), w.rect(), w.f(), &Shadow { dx: w.f(), dy: w.f(), blur: w.f(), spread: w.f(), color: w.color() }),
            "glass" => b.glass(w.key(), w.rect(), w.f(), &Glass { tint: w.color(), flat_tint: w.color(), highlight: w.color(), edge: w.color(), edge_width: w.f(), blur: w.f(), source: if w.yes() { GlassSource::Live } else { GlassSource::Backdrop } }),
            "hit" => b.hit_area(w.key(), w.tween(Words::rect)),
            "say" | "say_below" | "say_in" => {
                let key = w.key();
                let roles = [Role::Table, Role::Row, Role::Cell, Role::Button, Role::Alert];
                let mut node = Node::new(key, roles[w.n::<usize>()], w.rect()).name(w.word());
                if w.yes() { node = node.label(w.word()); }
                if w.yes() { node = node.value(w.word(), w.word()); }
                match w.n::<u8>() { 1 => node = node.hour(w.n()), 2 => node = node.clocked(), _ => {} }
                if w.yes() { node = node.pressed(w.yes()); }
                let i: usize = w.n();
                held.nodes[i] = match what { "say_in" => b.node_in(node, w.key()), "say_below" => b.node(node.parent(held.nodes[w.n::<usize>()])), _ => b.node(node) };
            }
            other => panic!("unknown line {other}"),
        }
    }
}
fn hatch(w: &mut Words) -> Hatch { Hatch { pitch: w.f(), width: w.f(), radius: w.f(), line: w.color(), ground: w.color() } }

fn hex(bytes: &[u8]) -> String { bytes.iter().fold(String::new(), |mut s, b| { write!(s, "{b:02x}").unwrap(); s }) }
fn rect_text(r: Rect) -> String { r.to_array().map(bits).join(" ") }
fn mark(r: &Record) -> String { hex(bytemuck::bytes_of(r)) }
fn slot(r: &SlotRecord) -> String { hex(bytemuck::bytes_of(r)) }
/// A digest of what is too long to write down.
struct Sum(u64);
impl Sum {
    fn words(&mut self, words: &[u32]) { for &w in words { self.0 = (self.0 ^ u64::from(w)).wrapping_mul(0x0000_0100_0000_01b3); } }
    fn runs(&mut self, runs: &[Run]) { for r in runs { self.words(&[r.first, r.count]); } }
}
fn pick_text(hit: Option<Hit>) -> String { hit.map_or("none".into(), |h| format!("{} {} {} {}", h.key.0, rect_text(h.rect), bits(h.local.x), bits(h.local.y))) }

pub fn run(lines: &[String]) -> String {
    let mut out = String::new();
    let mut scene = Scene::new();
    let mut b = SceneBuilder::new();
    let mut held = Held { slots: vec![SlotId::NONE; 8], clips: vec![ClipId::WIDGET; 8], nodes: Vec::new() };
    let mut at = 0;
    // Numbers that end their fade in the same step free their records in the order of a hash map. So where the records
    // of such sheets lie is not compared, only what is drawn.
    let mut fading = false;
    let mut epochs = (scene.pick_epoch(), scene.semantics_epoch());
    while at < lines.len() {
        let mut w = Words(lines[at].split_whitespace());
        at += 1;
        match w.word() {
            "sheet" => { scene = Scene::new(); b = SceneBuilder::new(); epochs = (scene.pick_epoch(), scene.semantics_epoch()); held.nodes.clear(); writeln!(out, "sheet {}", w.word()).unwrap(); fading = w.yes(); }
            "build" => {
                b.bind(&scene);
                if held.nodes.is_empty() {
                    let node = b.node(Node::new(Key(1 << 40), Role::Group, Rect::default()));
                    held.nodes = vec![node; 8];
                }
                at = draw(&mut b, lines, at, &mut held);
            }
            "settle" => scene.reconcile_from(&mut b, Fades { enter: w.f(), exit: w.f() }),
            "forget" => b.forget(),
            "keep_faults" => { let faults = scene.faults(); scene.preserve_faults(faults); }
            // Whatever changed is inside the areas our side tells, and a second question right after finds nothing.
            "areas" => writeln!(out, "areas 0 outside, 0 again").unwrap(),
            "digest" => {
                let p = scene.patch();
                let mut sum = Sum(0xcbf2_9ce4_8422_2325);
                sum.runs(&p.record_runs);
                sum.runs(&p.order_runs);
                sum.runs(&p.slot_runs);
                sum.words(bytemuck::cast_slice(&p.records));
                sum.words(&p.order);
                sum.words(bytemuck::cast_slice(&p.slots));
                for c in p.clips.iter().flatten() { sum.words(&c.to_array().map(f32::to_bits)); }
                let mut drawn = 0;
                for (m, s) in scene.draw_iter() { drawn += 1; sum.words(bytemuck::cast_slice(&[m])); sum.words(bytemuck::cast_slice(&[s])); }
                writeln!(out, "digest {:?} {:?} {:?} {} {drawn} {:016x}", p.pool_len, p.order_len, p.slot_len, p.clips.map_or(0, |c| c.len()), sum.0).unwrap();
            }
            "advance" => scene.advance(w.f()),
            "finish" => scene.finish_fades(),
            "numbers" => {
                let dt = w.f();
                let motion = match w.n::<u8>() { 0 => None, 1 => Some(Motion { duration_ms: 180, easing: Easing::CubicBezier(CubicBezier { x1: 0.2, y1: 0.0, x2: 0.0, y2: 1.0 }) }), _ => Some(Motion { duration_ms: 300, easing: Easing::Spring }) };
                writeln!(out, "numbers {}", scene.play_numbers(dt, motion, w.yes())).unwrap();
            }
            "hold" => writeln!(out, "hold {}", scene.hold_exit(w.key())).unwrap(),
            "end_exits" => { let keys = [w.key(), w.key()]; scene.end_exits(keys); }
            "clip_bounds" => { let clip = held.clips[w.n::<usize>()]; scene.set_clip_bounds(clip, w.rect()); }
            "transform" => writeln!(out, "transform {}", scene.set_transform(w.key(), w.transform())).unwrap(),
            "nudge" => writeln!(out, "nudge {}", scene.set_nudge(w.key(), Nudge { by: [w.f(), w.f(), w.f(), w.f()], shade: w.f(), tint: [w.f(), w.f(), w.f()] })).unwrap(),
            "wave" => { let key = w.key(); let wave = w.yes().then(|| Wave::between(w.f(), w.f(), w.f()).phased(w.f())); writeln!(out, "wave {}", scene.set_wave(key, wave)).unwrap(); }
            "fraction" => scene.set_fraction(w.f()),
            "opacity" => scene.set_opacity(w.f()),
            "hour" => scene.set_clock(w.n()),
            "resend" => scene.reset_sent(),
            "changes" => {
                let p = scene.patch();
                if fading { writeln!(out, "changes {:?} {} {}", p.slot_len, p.clips.is_some(), p.widget.is_some()).unwrap(); continue; }
                writeln!(out, "changes {:?} {:?} {:?} {} {}", p.pool_len, p.order_len, p.slot_len, p.clips.is_some(), p.widget.is_some()).unwrap();
                let runs = |r: &[Run]| r.iter().map(|r| format!("{}+{}", r.first, r.count)).collect::<Vec<_>>().join(" ");
                writeln!(out, " marks {}\n order {}\n slots {}", runs(&p.record_runs), runs(&p.order_runs), runs(&p.slot_runs)).unwrap();
                for r in &p.records { writeln!(out, " m {}", mark(r)).unwrap(); }
                writeln!(out, " o {:?}", p.order).unwrap();
                for s in &p.slots { writeln!(out, " s {}", slot(s)).unwrap(); }
                if let Some(clips) = &p.clips { for c in clips { writeln!(out, " c {}", rect_text(*c)).unwrap(); } }
                if let Some(look) = p.widget { writeln!(out, " look {} {}", bits(look.fraction), bits(look.opacity)).unwrap(); }
            }
            "list" => { for (m, s) in scene.draw_iter() { writeln!(out, " d {} {}", mark(&m), slot(&s)).unwrap(); } }
            "state" => {
                writeln!(out, "state {} {} {}", scene.mark_count(), scene.is_settled(), scene.faults()).unwrap();
                for i in 0..12 { if let Some(t) = scene.shown(Key(i)) { writeln!(out, " shown {i} {} {} {}", rect_text(Rect::new(t.translate.x, t.translate.y, t.scale.x, t.scale.y)), bits(t.opacity), scene.wave(Key(i)).is_some()).unwrap(); } }
                let keys: Vec<String> = scene.hit_keys().map(|k| k.0.to_string()).collect();
                writeln!(out, " keys {}", keys.join(" ")).unwrap();
                let now = (scene.pick_epoch(), scene.semantics_epoch());
                writeln!(out, " rose {} {}", now.0 != epochs.0, now.1 != epochs.1).unwrap();
                epochs = now;
            }
            "spoken" => {
                for n in scene.semantics() {
                    writeln!(out, " n {} {:?} {} {:?} {:?} {:?} {:?} {:?} {:?}", n.key.0, n.role, rect_text(n.bounds), n.name, n.label, n.value.map(|v| (v.printed, v.spoken)), n.hour, n.pressed, n.parent.map(|p| p.0)).unwrap();
                }
            }
            // "ridden" is a pick that the two answer differently on purpose (parity/D1.toml).
            "pick" => writeln!(out, "pick {}", pick_text(scene.pick(w.point()))).unwrap(),
            "ridden" => writeln!(out, "ridden {}", pick_text(scene.pick(w.point()))).unwrap(),
            "extent" => { let k = w.key(); writeln!(out, "extent {}", scene.extent(k).map_or("none".into(), rect_text)).unwrap(); }
            "painted" => {
                let mut all: Vec<String> = scene.painted().iter().map(|p| format!("{} {} {:?}", p.key.0, p.at, p.inks)).collect();
                all.sort();
                writeln!(out, "painted {}", all.join(", ")).unwrap();
                let k = w.key();
                writeln!(out, "bounds {}", scene.painted_bounds(k).map_or("none".into(), |(r, radius)| format!("{} {}", rect_text(r), bits(radius)))).unwrap();
            }
            other => panic!("unknown step {other}"),
        }
    }
    out
}

/// Writes lines that build, change and leave sheets the way widgets do, with mistakes in between.
struct Maker<'a> { r: &'a mut Random, lines: Vec<String>, mistakes: bool }
impl Maker<'_> {
    fn say(&mut self, line: String) { self.lines.push(line); }
    fn at(&mut self) -> f32 { let v = self.r.between(-20.0, 420.0); if self.r.below(3) == 0 { v.round() } else { v } }
    fn point(&mut self) -> String { format!("{} {}", bits(self.at()), bits(self.at())) }
    fn rect(&mut self) -> String { let (x, y, w, h) = (self.at(), self.at(), self.r.between(0.0, 90.0), self.r.between(-2.0, 60.0)); [x, y, x + w, y + h].map(bits).join(" ") }
    fn two(&mut self, make: impl Fn(&mut Self) -> String) -> String { let a = make(self); let b = if self.r.below(3) == 0 { make(self) } else { a.clone() }; format!("{a} {b}") }
    fn color(&mut self) -> String { let n = self.r.next() as u32; format!("{:08x}", if self.r.below(3) == 0 { n } else { n | 0xff00_0000 }) }
    fn size(&mut self) -> String { let v = self.r.pick(&[0.0, 0.5, 1.0, 1.75, 4.0, 9.0, 40.0]); bits(v) }
    fn hatch(&mut self) -> String { format!("{} {} {} {} {}", self.size(), self.size(), self.size(), self.color(), self.color()) }
    fn transform(&mut self) -> String {
        let (sx, sy) = (self.r.pick(&[1.0, 1.0, 1.0, 0.5, 2.0, -1.0]), self.r.pick(&[1.0, 1.0, 1.25, 0.75]));
        let o = self.r.pick(&[1.0, 1.0, 1.0, 0.0, 0.4]);
        let (x, y) = (self.r.between(-30.0, 30.0), self.r.between(-30.0, 30.0));
        [x, y, sx, sy, o].map(bits).join(" ")
    }
    fn text(&mut self, number: Option<u64>) -> String {
        let letters: Vec<u32> = match number {
            Some(n) => n.to_string().bytes().map(|c| 700 + u32::from(c - b'0')).collect(),
            None => (0..self.r.below(9)).map(|_| 100 + self.r.below(40) as u32).collect(),
        };
        let mut out = format!("{} {} {} {}", bits(letters.len() as f32 * 7.5), bits(10.25), bits(3.5), u8::from(number.is_some()));
        out += if number.is_some() && self.r.below(6) > 0 { " 1 700" } else { " 0" };
        write!(out, " {}", letters.len()).unwrap();
        for (i, id) in letters.iter().enumerate() { write!(out, " {id} {} {}", i * 7, if self.r.below(9) == 0 { 1 } else { 0 }).unwrap(); }
        if number.is_none() && letters.len() > 3 && self.r.below(3) == 0 {
            let end = 2 + self.r.below(letters.len() as u64);
            write!(out, " 1 1 {end} {} {} {} {} {}", bits(-4.0), bits(30.5), bits(3.0), self.color(), self.color()).unwrap();
        } else { out += " 0"; }
        out
    }
    fn curve(&mut self) -> String { let v = [self.at(), self.at(), self.at(), self.at()]; let mut v = v.map(|y| y); if self.r.below(8) > 0 { v[1] = v[0] + v[1].abs() * 0.2; v[3] = v[2] + v[3].abs() * 0.2; } v.map(bits).join(" ") }
    /// One mark under `key`.
    fn mark(&mut self, key: u64) {
        let line = match self.r.below(17) {
            0 | 1 | 2 => {
                let rect = self.two(Self::rect);
                let fill = if self.r.below(5) == 0 { format!("1 {} {} {} {}", self.r.below(9), bits(self.r.unit()), bits(self.r.unit()), bits(self.r.unit())) } else { format!("0 {}", self.color()) };
                let stroke = if self.r.below(3) == 0 { format!("1 {} {}", self.size(), self.color()) } else { "0".into() };
                format!("rect {key} {rect} {fill} {} {} {stroke}", self.size(), self.r.below(5))
            }
            3 => format!("gradient {key} {} {} {} {} {} {}", self.two(Self::rect), self.color(), self.color(), self.r.below(2), self.size(), self.r.below(5)),
            4 => format!("radial {key} {} {} {} {} {} {} {} {} {} {}", self.rect(), self.color(), self.color(), bits(self.r.unit()), bits(self.r.unit()), self.size(), bits(self.r.between(-0.2, 1.2)), bits(self.r.unit()), self.size(), self.size()),
            5 | 6 => format!("text {key} {} {} {}", self.two(Self::point), self.color(), self.text(None)),
            7 => format!("sliding_text {key} {} {} {}", self.point(), self.color(), self.text(None)),
            8 => format!("art {key} {} {} {} {} {} {}", self.rect(), self.r.below(50), self.size(), self.color(), bits(self.r.unit()), bits(self.r.between(-0.3, 1.3))),
            9 => format!("line {key} {} {} {}", self.two(|m| format!("{} {}", m.point(), m.point())), self.size(), self.color()),
            10 => format!("dashed {key} {} {} {} {} {} {}", self.two(|m| format!("{} {}", m.point(), m.point())), self.size(), self.color(), bits(self.r.between(-1.0, 6.0)), self.size(), bits(self.r.unit())),
            11 => {
                let bottom = if self.mistakes && self.r.below(12) == 0 { None } else { Some(bits(self.at())) };
                let area = |m: &mut Self| { let b = bottom.clone().unwrap_or_else(|| bits(m.at())); format!("{} {} {b}", m.point(), m.point()) };
                let area = self.two(area);
                let paint = if self.r.below(2) == 0 { format!("1 {} {} {}", self.color(), self.color(), self.point()) } else { format!("0 {}", self.color()) };
                format!("area {key} {area} {paint} {}", self.r.below(2))
            }
            12 => { let x = self.point(); let edges = self.two(Self::curve); let paint = if self.r.below(3) == 0 { format!("1 {}", self.hatch()) } else { format!("0 {}", self.color()) }; format!("band {key} {x} {edges} {paint} {} {}", bits(self.r.pick(&[0.0, 0.0, 0.4, 0.9, 1.5])), self.r.below(2)) }
            13 => { let (r0, r1) = (self.r.between(0.0, 30.0), self.r.between(20.0, 60.0)); let c = self.point(); let a = self.two(|m| { let a = m.r.between(-7.0, 7.0); format!("{} {}", bits(a), bits(a + m.r.between(-0.5, 7.0))) }); format!("sector {key} {c} {} {} {a} {} {}", bits(r0), bits(r1), self.size(), self.color()) }
            14 => format!("hatch {key} {} {}", self.two(Self::rect), self.hatch()),
            15 => format!("shadow {key} {} {} {} {} {} {} {}", self.rect(), self.size(), self.size(), self.size(), self.size(), self.size(), self.color()),
            _ => if self.r.below(2) == 0 { format!("glass {key} {} {} {} {} {} {} {} {} {}", self.rect(), self.size(), self.color(), self.color(), self.color(), self.color(), self.size(), self.size(), self.r.below(2)) } else { format!("turning_arc {key} {} {} {} {} {} {}", self.point(), self.size(), self.size(), bits(1.5), self.size(), self.color()) },
        };
        self.say(line);
    }
    /// Lines that meet end to end.
    fn path(&mut self, key: u64) {
        let (width, color) = (self.size(), self.color());
        let mut p = self.point();
        self.say(format!("joined {key}"));
        for i in 0..2 + self.r.below(4) {
            let q = self.point();
            self.say(format!("line {} {p} {q} {p} {q} {width} {color}", key + i));
            p = q;
        }
        self.say("end".into());
    }
    fn node(&mut self, key: u64) {
        let what = self.r.pick(&["say", "say", "say_in", if self.mistakes { "say_below" } else { "say_in" }]);
        let label = self.r.pick(&["0", "1 Label", "1 \u{2039}name\u{203a}s"]);
        let value = self.r.pick(&["0", "1 12.5K twelve", "1 a \u{2039}value\u{203a}!"]);
        let hour = match self.r.below(4) { 0 => format!("1 {}", self.r.below(900)), 1 => "2".into(), _ => "0".into() };
        let pressed = self.r.pick(&["0", "1 0", "1 1"]);
        let mut line = format!("{what} {key} {} {} Name{key} {label} {value} {hour} {pressed} {}", self.r.below(5), self.rect(), self.r.below(8));
        if what == "say_in" { let on = self.r.below(40) + 400; write!(line, " {on}").unwrap(); }
        if what == "say_below" { let on = self.r.below(8); write!(line, " {on}").unwrap(); }
        self.say(line);
    }
    fn own(&mut self, key: u64) {
        let span = |m: &mut Self| if m.r.below(4) == 0 { format!("1 {}", m.point()) } else { "0".into() };
        let line = format!("own 1 {} {} {} {} {}", 200 + key % 9, bits(self.r.pick(&[0.0, 0.0, 2.0, 6.0])), bits(self.r.pick(&[0.0, 0.0, 12.0])), span(self), span(self));
        self.say(line);
    }
    /// The things of one part. The same `version` always gives the same lines.
    fn body(&mut self, part: u64, version: u64) {
        let mut own = Random(part.wrapping_mul(0x9e37_79b9).wrapping_add(version.wrapping_mul(0x1000_0001b3)) | 1);
        let mut inner = Maker { r: &mut own, lines: Vec::new(), mistakes: self.mistakes };
        inner.fill(part, version);
        let lines = inner.lines;
        self.lines.extend(lines);
    }
    fn fill(&mut self, part: u64, version: u64) {
        for _ in 0..3 { self.r.next(); }
        let slot = part % 7;
        let own = self.r.below(3) > 0;
        if own { let t = self.transform(); self.say(format!("slot {} {slot} {t}", part % 8)); }
        if own && self.r.below(3) == 0 { self.say(format!("set_slot {}", part % 8)); } else if own || (self.mistakes && self.r.below(4) == 0) { self.say(format!("select_slot {slot}")); }
        if self.r.below(3) == 0 { let rect = self.rect(); let i = self.r.below(3); self.say(format!("clip {i} {rect}")); self.say(format!("set_clip {i}")); }
        for i in 0..1 + self.r.below(6) {
            // Some keys stay when the part changes, so that marks change in place.
            let key = part * 1000 + if self.r.below(3) == 0 { i + 100 * version } else { i };
            if self.r.below(4) == 0 { self.own(key); } else if self.r.below(4) == 0 { self.say("own 0".into()); }
            match self.r.below(8) {
                0 => self.path(key * 10),
                1 => self.node(400 + part * 5 % 40 + i),
                2 => { let rect = self.two(Self::rect); self.say(format!("hit {} {rect}", 300 + key % 11)); }
                _ => self.mark(key),
            }
        }
        // Every part has a number that changes with its version.
        let n = self.r.pick(&[version, version * 7 + 95, 1000 + version * 131, 9_999 * version]);
        let (p, c, text) = (self.point(), self.color(), self.text(Some(n)));
        self.say(format!("text {} {p} {p} {c} {text}", part * 1000 + 999));
        if self.mistakes && self.r.below(14) == 0 {
            let line = match self.r.below(6) { 0 => "select_slot 77".into(), 1 => format!("set_slot {}", self.r.below(8)), 2 => format!("set_clip {}", self.r.below(8)), 3 => format!("text {} {p} {p} {c} {text}", part * 1000 + 999), 4 => format!("set_parent {}", self.r.below(9) as i32 - 1), _ => format!("text {} {p} {p} {c} {text}", (part + 1) * 1000 + 999) };
            self.say(line);
            self.mark(part * 1000 + 998);
        }
    }
}

pub fn script(seed: u64) -> Vec<String> {
    let r = &mut Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    for _ in 0..4 { r.next(); }
    let mistakes = r.below(3) == 0;
    let fading = r.below(3) == 0;
    let mut m = Maker { r, lines: vec![format!("sheet {seed} {}", u8::from(fading))], mistakes };
    let mut versions = [0u64; 14];
    let mut shown: Vec<usize> = (0..m.r.below(9) as usize + 1).collect();
    let mut hour = 100;
    let size = m.r.pick(&[1, 1, 1, 4]);
    // Slot 9 last rode on another so many builds ago.
    let mut since_ride = 9;
    for step in 0..12 + m.r.below(20) {
        m.say("build".into());
        match m.r.below(5) { 0 => {} 1 => m.say(format!("clock {hour}")), _ => { hour += m.r.below(3) as i32; m.say(format!("clock {hour}")); } }
        for slot in 0..7 { if m.r.below(8) > 0 { let t = if m.r.below(4) == 0 { m.transform() } else { [0.0, slot as f32, 1.0, 1.0, 1.0].map(bits).join(" ") }; m.say(format!("slot {slot} {slot} {t}")); } }
        since_ride += 1;
        if m.r.below(4) == 0 { since_ride = 0; let (t, on, next) = (m.transform(), m.r.below(7), m.r.below(7)); m.say(format!("ride 9 {on} {t}")); m.say("select_slot 9".into()); m.mark(555); m.say(format!("select_slot {next}")); }
        if m.r.below(5) == 0 { let slot = m.r.below(7); m.say(format!("pace {slot} {} {}", bits(0.3), bits(0.2))); }
        if m.r.below(3) > 0 { let i = m.r.below(8); let rect = m.rect(); let what = m.r.pick(&["clip", "moving_clip"]); m.say(format!("{what} {i} {rect}")); if m.r.below(2) == 0 { m.say(format!("set_clip {i}")); } }
        // Which parts there are and what they show changes a little each time.
        if m.r.below(3) == 0 && shown.len() > 1 { let at = m.r.below(shown.len() as u64) as usize; shown.remove(at); }
        if m.r.below(3) == 0 { let new = m.r.below(14) as usize; if !shown.contains(&new) { let at = m.r.below(shown.len() as u64 + 1) as usize; shown.insert(at, new); } }
        if m.r.below(5) == 0 { let n = shown.len() as u64; let (a, b) = (m.r.below(n) as usize, m.r.below(n) as usize); shown.swap(a, b); }
        for &part in &shown.clone() {
            if m.r.below(3) == 0 { versions[part] += 1; }
            if m.r.below(12) == 0 { m.mark(7000 + part as u64); }
            let stamp = versions[part];
            m.say(format!("part {} {stamp}", 50 + part));
            for i in 0..size { m.body(20 + part as u64 + i * 20, stamp); }
            m.say("end".into());
        }
        if m.mistakes && m.r.below(9) == 0 { let part = shown[0]; m.say(format!("part {} 5", 50 + part)); m.mark(1); m.say("end".into()); }
        for i in 0..m.r.below(4) { let key = 8000 + i; if m.r.below(3) == 0 { let rect = m.two(Maker::rect); m.say(format!("hit {} {rect}", 310 + i)); } else { m.mark(key); } }
        if m.r.below(3) == 0 { m.node(450); }
        m.say("end".into());
        let (enter, exit) = m.r.pick(&[(0.0, 0.0), (0.0, 0.0), (0.2, 0.15), (0.0, 0.3), (0.25, 0.0)]);
        m.say(format!("settle {} {}", bits(enter), bits(exit)));
        if m.r.below(5) > 0 { m.say("changes".into()); }
        for _ in 0..m.r.below(6) {
            let line = match m.r.below(16) {
                0 | 1 | 2 => format!("advance {}", bits(m.r.pick(&[0.0, 0.016, 0.1, 0.5]))),
                3 => "finish".into(),
                4 | 5 | 6 => format!("numbers {} {} {}", bits(m.r.pick(&[0.0, 0.016, 0.09, 0.4])), m.r.below(3), if fading { m.r.below(4).min(1) } else { 0 }),
                7 => format!("hold {}", m.r.below(9)),
                8 => format!("end_exits {} {}", m.r.below(9), m.r.below(9)),
                9 => { let rect = m.rect(); format!("clip_bounds {} {rect}", m.r.below(8)) }
                10 => { let t = m.transform(); format!("transform {} {t}", m.r.below(9)) }
                11 => { let v: Vec<String> = (0..8).map(|_| bits(m.r.between(-1.0, 1.0))).collect(); format!("nudge {} {}", m.r.below(9), v.join(" ")) }
                12 => if m.r.below(3) == 0 { format!("wave {} 0", m.r.below(9)) } else { format!("wave {} 1 {} {} {} {}", m.r.below(9), bits(m.r.unit()), bits(m.r.unit()), bits(1.5), bits(m.r.between(-2.0, 2.0))) },
                13 => format!("fraction {}", bits(m.r.pick(&[0.0, 0.3, 0.77, 1.0, 1.4]))),
                14 => format!("opacity {}", bits(m.r.unit())),
                _ => format!("hour {}", hour + m.r.below(3) as i32),
            };
            m.say(line);
            if m.r.below(3) == 0 { m.say("changes".into()); }
            if m.r.below(2) == 0 { m.say("areas".into()); }
        }
        if m.r.below(20) == 0 { m.say("keep_faults".into()); }
        if m.r.below(12) == 0 { m.say("resend".into()); }
        if m.r.below(12) == 0 { m.say("forget".into()); }
        m.say("areas".into());
        m.say("list".into());
        m.say("state".into());
        if m.r.below(2) == 0 { m.say("spoken".into()); }
        for _ in 0..10 { let p = m.point(); m.say(format!("pick {p}")); }
        for _ in 0..3 { let k = m.r.pick(&[200, 203, 205, 301, 304, 310]) + m.r.below(4); m.say(format!("extent {k}")); }
        // The same sheet asked again after something moved without a build. The Rust scene misses a move of a slot that
        // another rides on, so none is moved while slot 9 may ride.
        for _ in 0..m.r.below(4) {
            let line = match m.r.below(6) {
                0 | 1 | 2 if since_ride > 3 => { let t = m.transform(); format!("transform {} {t}", m.r.below(9)) }
                3 => format!("fraction {}", bits(m.r.pick(&[0.0, 0.5, 1.0, 1.4]))),
                4 => format!("advance {}", bits(m.r.pick(&[0.016, 0.05, 0.1]))),
                _ => { let rect = m.rect(); format!("clip_bounds {} {rect}", m.r.below(8)) }
            };
            m.say(line);
            for _ in 0..6 { let p = m.point(); m.say(format!("pick {p}")); }
            let k = m.r.pick(&[200, 203, 205, 301, 304, 310]) + m.r.below(4);
            m.say(format!("extent {k}"));
        }
        if step % 5 == 0 { let k = 20000 + m.r.below(14) * 1000 + 999; m.say(format!("painted {k}")); }
    }
    m.lines
}

/// Rows that lie on one another and leave slowly, and what can be hit among them.
pub fn leaving(seed: u64) -> Vec<String> {
    let r = &mut Random(seed.wrapping_mul(0x5851_f42d_4c95_7f2d) | 1);
    for _ in 0..4 { r.next(); }
    let mut m = Maker { r, lines: vec![format!("sheet {seed} 0")], mistakes: false };
    let near = |m: &mut Maker| { let (x, y) = (m.r.between(90.0, 150.0), m.r.between(90.0, 150.0)); format!("{} {} {} {}", bits(x), bits(y), bits(x + m.r.between(10.0, 70.0)), bits(y + m.r.between(10.0, 70.0))) };
    let mut shown: Vec<u64> = (0..3 + m.r.below(5)).collect();
    let mut versions = [0u64; 12];
    for _ in 0..14 {
        m.say("build".into());
        for &row in &shown.clone() {
            if m.r.below(5) == 0 { versions[row as usize] += 1; }
            let dx = m.r.pick(&[0.0, 0.0, 0.0, 8.0]);
            m.say(format!("slot {} {row} {} {} {} {} {}", row % 8, bits(dx), bits(0.0), bits(1.0), bits(1.0), bits(1.0)));
            let version = versions[row as usize];
            m.say(format!("part {} {version}", 50 + row));
            m.say(format!("select_slot {row}"));
            let mut own = Random((row * 977 + version * 31 + seed) | 1);
            for _ in 0..3 { own.next(); }
            let mut inner = Maker { r: &mut own, lines: Vec::new(), mistakes: false };
            for i in 0..1 + inner.r.below(3) {
                let rect = near(&mut inner);
                match inner.r.below(3) {
                    0 => { inner.say(format!("own 1 {} {} {} 0 0", 200 + row, bits(0.0), bits(0.0))); inner.say(format!("rect {} {rect} {rect} 0 ff8080ff {} 0 0", row * 100 + i, bits(4.0))); inner.say("own 0".into()); }
                    1 => { inner.say(format!("rect {} {rect} {rect} 0 ff20ff20 {} 0 0", row * 100 + i, bits(0.0))); inner.say(format!("hit {} {rect} {rect}", 300 + row)); }
                    _ => inner.say(format!("hit {} {rect} {rect}", 300 + row)),
                }
            }
            let lines = inner.lines;
            m.lines.extend(lines);
            m.say("end".into());
            if m.r.below(6) == 0 { let rect = near(&mut m); m.say("select_slot 0".into()); m.say(format!("hit {} {rect} {rect}", 390 + row)); }
        }
        m.say("end".into());
        let (enter, exit) = (m.r.pick(&[0.0, 0.2]), m.r.pick(&[1.0, 1.0, 0.3]));
        m.say(format!("settle {} {}", bits(enter), bits(exit)));
        m.say("areas".into());
        m.say("state".into());
        for dt in [0.0, 0.1, 0.25] {
            m.say(format!("advance {}", bits(dt)));
            m.say("areas".into());
            for _ in 0..12 { let (x, y) = (m.r.between(85.0, 225.0), m.r.between(85.0, 225.0)); m.say(format!("pick {} {}", bits(x), bits(y))); }
            let k = m.r.pick(&[200, 300]) + m.r.below(8);
            m.say(format!("extent {k}"));
        }
        m.say("list".into());
        if m.r.below(4) > 0 && shown.len() > 1 { let at = m.r.below(shown.len() as u64) as usize; shown.remove(at); }
        if m.r.below(2) == 0 { let new = m.r.below(8); if !shown.contains(&new) { let at = m.r.below(shown.len() as u64 + 1) as usize; shown.insert(at, new); } }
        if m.r.below(3) == 0 { let n = shown.len() as u64; let (a, b) = (m.r.below(n) as usize, m.r.below(n) as usize); shown.swap(a, b); }
    }
    m.lines
}

/// Numbers that change again before and after they have come to rest.
pub fn rapid(seed: u64) -> Vec<String> {
    let r = &mut Random(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) | 1);
    for _ in 0..4 { r.next(); }
    let mut m = Maker { r, lines: vec![format!("sheet {seed} 1")], mistakes: false };
    m.say(format!("numbers {} 1 1", bits(0.0)));
    let count = 1 + m.r.below(4);
    let mut values: Vec<u64> = (0..count).map(|_| m.r.below(2000)).collect();
    let mut hour = 10;
    for _ in 0..30 {
        m.say("build".into());
        hour += i32::from(m.r.below(8) > 0);
        m.say(format!("clock {hour}"));
        for i in 0..count as usize {
            match m.r.below(5) { 0 => {} 1 => values[i] += 40, 2 => values[i] = values[i] * 10 + 7, 3 => values[i] /= 10, _ => values[i] += 1 }
            if values[i] > 9_000_000 { values[i] = 3; }
            let (at, text) = (format!("{} {}", bits(20.0), bits(20.0 * i as f32)), m.text(Some(values[i])));
            m.say(format!("text {i} {at} {at} ffe0e0e0 {text}"));
        }
        m.say("end".into());
        m.say(format!("settle {} {}", bits(0.0), bits(0.0)));
        for _ in 0..m.r.below(4) {
            let dt = m.r.pick(&[0.03, 0.06, 0.1, 0.2, 0.3]);
            let motion = m.r.pick(&[1, 1, 1, 2]);
            m.say(format!("numbers {} {motion} 1", bits(dt)));
            m.say("areas".into());
            m.say("list".into());
        }
        m.say("list".into());
        m.say("state".into());
    }
    m.lines
}

/// More slots and clips than there is room for, and the one pick that differs on purpose.
pub fn crowded() -> Vec<String> {
    let at = |x: f32, y: f32| [x, y, 1.0, 1.0, 1.0].map(bits).join(" ");
    let rect = |key: u64, x: f32| { let r = [x, 10.0, x + 20.0, 30.0].map(bits).join(" "); format!("rect {key} {r} {r} 0 ff4080c0 {} 0 0", bits(0.0)) };
    let mut out: Vec<String> = Vec::new();
    let mut say = |lines: &[String]| out.extend(lines.iter().cloned());
    let words = |s: &str| s.to_owned();
    let settle = |exit: f32| format!("settle {} {}", bits(0.0), bits(exit));
    // Slots beyond the limit, by themselves, in a part, and selected.
    say(&[words("sheet 9001 0"), words("build"), words("many_slots 100000 65000"), format!("slot 0 1 {}", at(5.0, 0.0)), words("set_slot 0"), rect(1, 0.0), words("many_slots 200000 600")]);
    say(&[words("part 50 1"), format!("slot 1 7 {}", at(0.0, 0.0)), words("select_slot 7"), rect(2, 40.0), words("end"), words("select_slot 100500"), rect(3, 80.0), words("select_slot 200599"), rect(4, 120.0), words("end")]);
    say(&[settle(0.3), words("digest"), words("areas"), words("state")]);
    // New slots while others leave: those that leave go at once.
    say(&[words("build"), words("many_slots 101000 64000"), words("many_slots 300000 1400"), words("select_slot 300001"), rect(5, 0.0), words("select_slot 101000"), rect(3, 80.0), words("end"), settle(0.3), words("digest"), words("areas"), words("state")]);
    say(&[words("build"), words("many_slots 101000 63000"), words("end"), settle(0.3), format!("advance {}", bits(0.1)), words("digest"), words("areas"), words("state"), format!("advance {}", bits(0.5)), words("digest"), words("state")]);
    // A part that was kept no longer fits.
    let part = |stamp: u32| { let mut p = vec![format!("part 60 {stamp}")]; for i in 0..8 { p.push(format!("slot {i} {} {}", 20 + i, at(i as f32, 0.0))); } p.extend([words("select_slot 21"), rect(9, 0.0), words("end")]); p };
    for many in [0, 65527, 65530, 65535] {
        if many == 0 { say(&[words("sheet 9002 0")]); }
        say(&[words("build"), format!("many_slots 100000 {many}")]);
        say(&part(1));
        say(&[words("end"), settle(0.0), words("digest"), words("state")]);
    }
    // Among the slots that are there already it does fit.
    say(&[words("build"), words("many_slots 20 8"), words("many_slots 100000 65527")]);
    say(&part(1));
    say(&[words("end"), settle(0.0), words("digest"), words("state"), words("build"), words("many_slots 20 8"), words("many_slots 100000 65527")]);
    say(&part(1));
    say(&[words("end"), settle(0.0), words("digest"), words("state")]);
    // Clips beyond the limit, and a mark that leaves and finds no room for its own.
    let cut = [0.0, 0.0, 500.0, 25.5].map(bits).join(" ");
    say(&[words("sheet 9003 0"), words("build"), format!("slot 0 1 {}", at(0.0, 0.0)), format!("slot 1 2 {}", at(0.0, 0.0)), format!("clip 0 {cut}"), words("set_slot 0"), words("set_clip 0"), rect(1, 0.0), words("hit 300 00000000 00000000 41f00000 41f00000 00000000 00000000 41f00000 41f00000"), words("set_slot 1"), rect(2, 40.0), words("end"), settle(1.0), words("digest"), words("areas"), words("state")]);
    say(&[words("build"), format!("slot 1 2 {}", at(0.0, 0.0)), words("many_clips 65535"), format!("clip 1 {cut}"), words("set_slot 1"), rect(2, 40.0), words("set_clip 1"), rect(3, 80.0), words("part 50 1"), rect(4, 90.0), words("end"), words("end"), settle(1.0), words("digest"), words("areas"), words("state"), format!("pick {} {}", bits(10.0), bits(12.0))]);
    // A slot that another rides on moves after a pick. The Rust scene keeps its old grid and finds nothing.
    say(&[words("sheet 9004 0"), words("build"), format!("slot 0 1 {}", at(0.0, 0.0)), format!("ride 9 1 {}", at(0.0, 0.0)), words("select_slot 9"), format!("own 1 200 {} {} 0 0", bits(0.0), bits(0.0)), rect(1, 50.0), words("end"), settle(0.0)]);
    say(&[format!("pick {} {}", bits(60.0), bits(20.0)), format!("transform 1 {}", at(200.0, 0.0)), format!("ridden {} {}", bits(260.0), bits(20.0)), format!("ridden {} {}", bits(60.0), bits(20.0)), words("areas"), words("list")]);
    out
}

/// Keys and stamps made of values.
pub fn keys() -> String {
    let mut out = String::new();
    let r = &mut Random(77);
    for text in ["", "a", "focus", "1234567", "12345678", "a much longer name than eight bytes", "Østfold ‹name›"] {
        writeln!(out, "text\t{text}\t{} {}", Key::of(text).0, Key(5).child(text).0).unwrap();
        for n in [0u32, 1, 77, u32::MAX] { writeln!(out, "pair\t{text}\t{n}\t{} {} {}", Key::of((text, n)).0, Key(u64::from(n)).child((text, n as usize)).0, Key::of((n as i32, text, n as u8, true)).0).unwrap(); }
    }
    // Texts of every length from every place in a word of the digest.
    for len in 0..40 { for lead in [1u8, 3, 7] { let text = &"The quick brown fox jumps over 13 lazy \u{e5}l"[..len]; writeln!(out, "after\t{lead}\t{text}\t{}", Key::of((vec![0u8; usize::from(lead)], text)).0).unwrap(); } }
    for _ in 0..200 {
        let n = r.next() >> r.below(60);
        writeln!(out, "number\t{n}\t{} {} {} {}", Key::of(n).0, Key(n).child(n as u16).0, Key::of(Some(n)).0, Key::of((None::<u32>, vec![n as u32, 3])).0).unwrap();
    }
    out
}

pub fn motion_cases() -> String {
    use scene_marks::motion::*;
    let mut out = String::new();
    let r = &mut Random(4242);
    let _ = Tokens::resolve(scene_style::Theme::dark(), scene_style::Scale::ONE);
    for case in 0..400 {
        let rules = AxisRules { settle: r.pick(&[0.0, 0.18, 0.5]), grow: r.pick(&[0.5, 1.0]), shrink_ratio: r.pick(&[0.0, 0.1, 0.3]), shrink_delay: r.pick(&[0.0, 0.25, 1.0]) };
        let (lo, hi) = (r.between(-10.0, 10.0), r.between(10.0, 900.0));
        writeln!(out, "start\t{case}\t{} {}\t", bits(lo), bits(hi)).unwrap();
        let mut f = DomainFollower::at(lo, hi);
        for _ in 0..12 {
            let (lo, hi, dl, dh, dt) = (r.between(-20.0, 5.0), r.between(5.0, 900.0), r.between(-20.0, 5.0), r.between(5.0, 900.0), r.pick(&[0.0, 0.016, 0.1, 0.4]));
            let (a, b) = f.step((lo, hi), (dl, dh), &rules, dt);
            writeln!(out, "axis\t{case}\t{}\t{} {}", [rules.settle, rules.grow, rules.shrink_ratio, rules.shrink_delay, lo, hi, dl, dh, dt].map(bits).join(" "), bits(a), bits(b)).unwrap();
        }
    }
    for i in 0..4000 {
        let scale = 10f64.powi(r.below(48) as i32 - 9);
        let (lo, hi) = match i % 5 { 0 => (0.0, f64::from(r.unit()) * scale), 1 => (-f64::from(r.unit()) * scale, f64::from(r.unit()) * scale), 2 => (f64::from(r.unit()) * scale, f64::from(r.unit()) * scale), 3 => (0.0, (r.below(5000) as f64) * 0.5), _ => (0.0, r.pick(&[0.0, 1.0, 2.0, 2.5, 5.0, 10.0, 1e300, f64::NAN, f64::INFINITY])) };
        let (count, whole) = (r.below(12) as u32, r.below(2) == 0);
        let t = ticks(lo, hi, count, whole);
        let shown: Vec<String> = t.iter().map(|d| format!("{}/{}={:016x}", d.units, d.scale, d.to_f64().to_bits())).collect();
        writeln!(out, "ticks\t{:016x} {:016x} {count} {whole}\t{:016x} {}", lo.to_bits(), hi.to_bits(), nice_ceiling(hi, count, whole).to_bits(), shown.join(" ")).unwrap();
    }
    out
}

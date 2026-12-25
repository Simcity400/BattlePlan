use crate::{dump::{self, Dump, Effects, word}, tell::{Bytes, Told}};
use content_reader_gui::gui::native::{self, Element, Kind};
use std::fmt::Write as _;
use viewer_native_gui::native_gui::{
    self, Bindings, GridPositioner, Layout, Part, Pointed, Refusals, Region, Resources, SpriteSetter, Texture, container_frame,
    lifecycle::{Admission, Instance, MapIconPool, Pool, Rewrote, SlotId, Tick, Unknown}, pointer::{self, Input, LAST, Place, PointerState, Sound, Step}, text_sprites, widgets,
};

pub struct Dice(pub u64);
impl Dice {
    pub fn next(&mut self) -> u64 { self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407); self.0 >> 33 }
    pub fn below(&mut self, most: usize) -> usize { (self.next() % most as u64) as usize }
    pub fn odds(&mut self, of: usize) -> bool { self.below(of) == 0 }
    pub fn between(&mut self, low: i32, high: i32) -> i32 { low + self.below((high - low + 1) as usize) as i32 }
    pub fn unit(&mut self) -> f32 { self.below(4097) as f32 / 4096.0 }
    pub fn of<'a, T>(&mut self, all: &'a [T]) -> &'a T { &all[self.below(all.len())] }
}

pub struct Play<'a> {
    pub told: &'a Told<'a>,
    pub guis: &'a native::Guis,
    pub effects: &'a Effects,
    pub viewport: [i32; 2],
    pub v: usize,
    pub items: &'a [Vec<u8>],
    pub sprites: &'a [Vec<u8>],
    pub boxes: &'a [Vec<u8>],
    pub steps: usize,
    pub show: Option<&'a str>,
    pub script: Bytes,
    pub out: String,
    label: String,
    step: usize,
    pub dice: Dice,
}

fn control_text(dice: &mut Dice) -> String {
    let mut out = String::new();
    const PIECES: [&str; 40] = ["Berlin", " ", " ", " ", "4th Army", "\n", "a", "", "Ägypten & Łódź", "\u{11}R", "\u{11}G", "\u{11}!", "\u{11}!", "\u{11}q", "\u{11}", "\u{12}GER", "\u{12}ZZZ", "\u{12}NOR", "\u{12}SO", "\u{1f}GER_fascism", "\u{1f}ab", "\u{13}GFX_convoy_texticon", "\u{13}convoy_texticon", "\u{13}army_experience ", "\u{13}nothing_like_it", "\u{13}decision_icon_small|2", "\u{14}", "\u{1a}5", "1.234,5", "Westkaukasisches", "-", "–", "日本", "\u{2039}not recorded\u{203a}", "\u{2039}not recorded\u{203a} 5", "\u{2039}partial\u{203a}", "Wide Wide Wide Wide Wide Wide", "\u{a0}", "\t", "To AV fi."];
    for _ in 0..dice.below(9) { out.push_str(dice.of(&PIECES)) }
    out
}

impl<'a> Play<'a> {
    #[expect(clippy::too_many_arguments, reason = "one call")]
    pub fn new(told: &'a Told<'a>, guis: &'a native::Guis, effects: &'a Effects, viewport: [i32; 2], v: usize, items: &'a [Vec<u8>], sprites: &'a [Vec<u8>], boxes: &'a [Vec<u8>], steps: usize, show: Option<&'a str>) -> Self {
        Self { told, guis, effects, viewport, v, items, sprites, boxes, steps, show, script: Bytes::default(), out: String::new(), label: String::new(), step: 0, dice: Dice(1) }
    }
    fn line(&mut self, what: &str, dump: String) {
        let head = format!("{}|{} {what}", self.label, self.step);
        writeln!(self.out, "{head} {:016x} {}", dump::hash(&dump), dump.len()).unwrap();
        if self.show.is_some_and(|show| head.starts_with(show)) { writeln!(self.out, "{{\n{dump}}}").unwrap() }
        self.step += 1;
    }
    fn say(&mut self, what: &str, put: impl FnOnce(&mut Dump<'_>)) {
        let mut own = Dump::new(self.effects);
        put(&mut own);
        let text = own.text;
        self.line(what, text);
    }
    fn begin(&mut self, kind: u8, name: &[u8]) {
        self.label = format!("{}{}|{}", kind as char, word(name), self.v);
        self.step = 0;
        self.dice = Dice(dump::hash(&self.label));
        self.script.u8(kind);
        self.script.t(name);
        self.script.u8(self.v as u8);
    }
    fn result<T>(&mut self, what: &str, own: &Result<T, Refusals>, put: impl FnOnce(&mut Dump<'_>, &T)) {
        self.say(what, |d| match own { Ok(own) => { put(d, own); d.end() } Err(why) => d.refusals(why) });
    }

    pub fn window(&mut self, name: &[u8]) {
        let Some(root) = self.guis.template(name) else { return };
        self.begin(b'W', name);
        let all = dump::elements(root);
        let mut instance = match Instance::construct(root, self.viewport, self.told) {
            Ok(own) => own,
            Err(why) => { self.say("new", |d| { d.raw("!"); d.t(&why); d.end() }); return }
        };
        self.say("new", |d| { for own in &all { d.t(&own.path) } d.end() });
        self.looks(root, &all, &instance);
        let at = |all: &[&Element], own: &Element| all.iter().position(|one| std::ptr::eq(*one, own)).unwrap();
        let mut game = Game { root, all: &all, last: None, pointer: PointerState::default(), time: 0.0 };
        self.lay(&mut game, &instance, true, 1, None);
        self.script.u8(b'g'); self.script.n(0);
        instance.gui_show(root, root).unwrap();
        for time in [0.0f32, 0.016, 0.35, 1.2, 4.0] {
            self.tick(&mut game, &mut instance, time);
            self.lay(&mut game, &instance, true, 1, None);
            self.lay(&mut game, &instance, true, 1, None);
        }
        self.script.u8(b'S');
        instance.settle_transitions();
        self.tick(&mut game, &mut instance, 4.1);
        self.lay(&mut game, &instance, true, 1, None);
        self.state(&mut game, &mut instance);
        let known: Vec<&Element> = all.iter().copied().filter(|own| instance.clone().control(root, own).is_ok()).collect();
        let kinds: Vec<Vec<usize>> = [Kind::Container, Kind::Grid, Kind::TextBox, Kind::Icon, Kind::Button, Kind::ListBox, Kind::SmoothListBox, Kind::EditBox, Kind::List, Kind::Checkbox].iter().map(|kind| known.iter().filter(|own| own.kind == *kind).map(|own| at(&all, own)).collect()).collect();
        let any: Vec<usize> = known.iter().map(|own| at(&all, own)).collect();
        for step in 0..self.steps {
            self.act(&mut game, &mut instance, &kinds, &any);
            if step % 3 == 2 { let time = game.time + *self.dice.of(&[0.0f32, 0.016, 0.1, 0.7, 5.0]); self.tick(&mut game, &mut instance, time) }
            if step % 9 == 8 { self.state(&mut game, &mut instance) }
            let (regions, stamp, flags) = (!self.dice.odds(5), 1 + u64::from(self.dice.odds(9)), if self.dice.odds(4) { Some(3) } else { None });
            self.lay(&mut game, &instance, regions, stamp, flags);
        }
        let room = [self.dice.between(100, 900), self.dice.between(100, 700)];
        self.script.u8(b'I'); self.script.i(&room);
        let made = Instance::construct_in(root, self.viewport, room, self.told).map(|mut own| { own.gui_show(root, root).unwrap(); own.tick(root, self.told, Tick { time: 0.0, dt: 0.0 }).unwrap(); own.layout_with_regions(root, self.told, None, true) });
        self.say("within", |d| match &made { Ok(Ok(Some(own))) => d.layout(own), Ok(Ok(None)) => d.raw("hidden"), Ok(Err(why)) => d.refusals(why), Err(why) => d.t(why) });
        self.script.u8(0);
    }

    fn looks(&mut self, root: &Element, all: &[&Element], instance: &Instance) {
        let viewport = self.viewport;
        self.say("frames", |d| for (at, own) in all.iter().enumerate() {
            if own.container().is_none() { continue }
            for parent in [viewport, [333, 77]] { d.n(at); match container_frame(own, Some(parent)) { Ok(own) => { d.is(&own.at); d.is(&own.size); d.is(&own.content_at); d.is(&own.content_size) } Err(why) => d.t(why) } }
            d.end();
        });
        let number = |own: Option<&Element>| own.and_then(|own| all.iter().position(|one| std::ptr::eq(*one, own)));
        let mut text = String::new();
        let count = 10.min(all.len());
        self.script.n(count);
        for _ in 0..count {
            let (around, like) = (self.dice.below(all.len()), self.dice.below(all.len()));
            let around = if self.dice.odds(2) { 0 } else { around };
            let name = all[like].name_bytes();
            let name = String::from_utf8_lossy(if self.dice.odds(9) { b"no_such" } else { name }).into_owned();
            let name = if self.dice.odds(3) { name.to_uppercase() } else { name };
            self.script.n(around); self.script.n(like); self.script.t(&name);
            let own = all[around];
            write!(text, "{:?} {:?} ", number(own.find(all[like].kind.clone(), &name)), number(own.find_recursive(all[like].kind.clone(), &name))).unwrap();
            let path = all[like].path.strip_prefix(&root.path).unwrap_or("x").trim_start_matches('/').to_owned();
            self.script.t(&path);
            write!(text, "{:?} {:?} ", number(root.path_named(&path)), number(instance.element_at_path(root, &all[like].path).ok())).unwrap();
            self.script.t(&all[like].path);
        }
        text.push('\n');
        self.line("finds", text);
        let mut assets = native_gui::assets_in(root, &|name| self.guis.template(name), self.told.localisation());
        if self.dice.odds(3) { self.script.b(true); let text = control_text(&mut self.dice); self.script.t(&text); assets.add_text(&text) } else { self.script.b(false) }
        self.say("assets", |d| for own in [&assets.sprites, &assets.fonts, &assets.textures] { d.n(own.len()); for name in own { d.t(name) } d.end() });
    }

    fn tick(&mut self, game: &mut Game<'_>, instance: &mut Instance, time: f32) {
        let dt = time - game.time;
        game.time = time;
        self.script.u8(b't'); self.script.f(&[time, dt]);
        let done = instance.tick(game.root, self.told, Tick { time, dt });
        if let Err(why) = done { self.say("tick", |d| d.t(why)) }
    }
    fn state(&mut self, game: &mut Game<'_>, instance: &mut Instance) {
        self.script.u8(b's');
        self.say("state", |d| d.state(instance, game.root, game.all));
    }
    fn lay(&mut self, game: &mut Game<'_>, instance: &Instance, regions: bool, stamp: u64, flags: Option<u64>) {
        self.script.u8(b'l'); self.script.b(regions); self.script.u32(stamp as u32); self.script.o(flags, |b, own| b.u32(own as u32));
        let laid = instance.layout_kept_arc_flagged(game.root, self.told, regions, stamp, flags);
        self.say("lay", |d| match &laid {
            Ok(Some(own)) => d.layout(own),
            Ok(None) => d.raw("hidden"),
            Err(why) => d.refusals(why),
        });
        game.last = laid.ok().flatten().as_deref().cloned();
    }

    fn act(&mut self, game: &mut Game<'_>, instance: &mut Instance, kinds: &[Vec<usize>], any: &[usize]) {
        let [containers, grids, texts, icons, buttons, lists, smooth, edits, plain, checks] = kinds else { unreachable!() };
        let root = game.root;
        let pick = |dice: &mut Dice, from: &Vec<usize>| -> usize { if from.is_empty() || dice.odds(12) { any[dice.below(any.len())] } else { from[dice.below(from.len())] } };
        macro_rules! attempt { ($op:expr, $at:expr, $call:expr, $tell:expr) => {{
            let mut next = instance.clone();
            let call: Result<(), String> = $call(&mut next);
            if call.is_ok() { self.script.u8($op); self.script.n($at); $tell(&mut self.script); *instance = next }
        }}; }
        let drawn = |dice: &mut Dice| -> usize { let from = if dice.odds(2) && !icons.is_empty() { icons } else { buttons }; if from.is_empty() || dice.odds(12) { any[dice.below(any.len())] } else { from[dice.below(from.len())] } };
        match self.dice.below(34) {
            0 => { let (at, to) = (pick(&mut self.dice, containers), [self.dice.between(-40, 900), self.dice.between(-40, 700)]); attempt!(b'p', at, |own: &mut Instance| own.set_position(root, game.all[at], to), |b: &mut Bytes| b.i(&to)) }
            1 => {
                let (at, to) = (pick(&mut self.dice, containers), [self.dice.between(0, 900), self.dice.between(0, 700)]);
                self.script.u8(b'z'); self.script.n(at); self.script.i(&to);
                let done = instance.set_size(root, game.all[at], to, self.told);
                self.result("set_size", &done, |_, ()| {});
            }
            2 => { let at = pick(&mut self.dice, containers); attempt!(b'h', at, |own: &mut Instance| own.show(root, game.all[at]), |_: &mut Bytes| {}) }
            3 => { let at = pick(&mut self.dice, containers); attempt!(b'g', at, |own: &mut Instance| own.gui_show(root, game.all[at]), |_: &mut Bytes| {}) }
            4 => { let at = if self.dice.odds(6) { 0 } else { *self.dice.of(any) }; attempt!(b'H', at, |own: &mut Instance| own.hide(root, game.all[at]), |_: &mut Bytes| {}) }
            5 => { let (at, hide) = (*self.dice.of(any), self.dice.odds(2)); attempt!(b'f', at, |own: &mut Instance| own.set_hide_flag(root, game.all[at], hide), |b: &mut Bytes| b.b(hide)) }
            6 => { let (at, value, children) = (pick(&mut self.dice, containers), self.dice.unit(), self.dice.odds(2)); attempt!(b'o', at, |own: &mut Instance| own.set_opacity(root, game.all[at], value, children), |b: &mut Bytes| { b.f(&[value]); b.b(children) }) }
            7..=11 => self.control(game, instance, kinds, any),
            12 | 13 => {
                let at = drawn(&mut self.dice);
                let name = match self.dice.below(16) { 0 => b"GFX_no_such_sprite".to_vec(), 1 if !self.boxes.is_empty() => self.dice.of(self.boxes).clone(), _ => self.dice.of(self.sprites).clone() };
                let setter = self.dice.below(3);
                let own = [SpriteSetter::Button, SpriteSetter::ButtonStandard, SpriteSetter::Icon][setter];
                attempt!(b'i', at, |next: &mut Instance| next.set_sprite(root, game.all[at], &name, own), |b: &mut Bytes| { b.t(&name); b.u8(setter as u8) });
                self.script.u8(b'?'); self.script.t(&name);
                let found = native_gui::sprite_resolves(&name, self.told);
                self.say("resolves", |d| d.b(found));
            }
            14 => { let (at, frame) = (drawn(&mut self.dice), self.dice.between(-1, 9)); attempt!(b'F', at, |own: &mut Instance| own.set_frame(root, game.all[at], frame), |b: &mut Bytes| b.i(&[frame])) }
            15 => { let (at, value) = (drawn(&mut self.dice), self.dice.between(-10, 120_000)); attempt!(b'v', at, |own: &mut Instance| own.set_progress_float_value(root, game.all[at], value), |b: &mut Bytes| b.i(&[value])) }
            16..=18 => { let at = match self.dice.below(3) { 0 => pick(&mut self.dice, buttons), 1 => pick(&mut self.dice, edits), _ => pick(&mut self.dice, texts) }; let text = control_text(&mut self.dice); attempt!(b'T', at, |own: &mut Instance| own.set_text(root, game.all[at], &text, self.told), |b: &mut Bytes| b.t(&text)) }
            19 => {
                let at = pick(&mut self.dice, texts);
                let told = self.told;
                attempt!(b'C', at, |own: &mut Instance| {
                    own.control(root, game.all[at])?.text = None;
                    match own.layout(root, told, None) { Err(why) if why.iter().any(|own| own.detail.contains("through Instance::control")) => Err("a text with a scrollbar".into()), _ => Ok(()) }
                }, |_: &mut Bytes| {});
            }
            20 => {
                let (at, lines) = (pick(&mut self.dice, texts), self.dice.below(6));
                self.script.u8(b'L'); self.script.n(at); self.script.n(lines);
                let done = instance.set_text_scroll_lines(root, game.all[at], lines, self.told);
                self.say("lines", |d| if let Err(why) = done { d.t(why) });
            }
            21 => {
                let (at, way, wheel) = (pick(&mut self.dice, texts), self.dice.between(-2, 2), self.dice.odds(2));
                self.script.u8(b'r'); self.script.n(at); self.script.i(&[way]); self.script.b(wheel);
                let done = instance.scroll_text(root, game.all[at], way, wheel, self.told);
                self.say("scroll", |d| if let Err(why) = done { d.t(why) });
            }
            22 => {
                let (at, hidden) = (pick(&mut self.dice, containers), self.dice.odds(2));
                self.script.u8(b'y'); self.script.n(at); self.script.b(hidden);
                let done = instance.synchronize_scroll(root, game.all[at], self.told, hidden);
                self.result("synchronize", &done, |_, ()| {});
            }
            23 => {
                let (at, vertical, by, wheel) = (pick(&mut self.dice, containers), !self.dice.odds(4), self.dice.between(-1, 1), self.dice.odds(2));
                self.script.u8(b'w'); self.script.n(at); self.script.b(vertical); self.script.i(&[by * if wheel { 120 } else { 1 }]); self.script.b(wheel);
                let done = if wheel { instance.wheel_scroll(root, game.all[at], vertical, by * 120, self.told) } else { instance.step_scroll(root, game.all[at], vertical, by, self.told) };
                self.result("wheel", &done, |_, ()| {});
            }
            24 => {
                let (at, vertical, to) = (pick(&mut self.dice, containers), !self.dice.odds(4), self.dice.between(-20, 600));
                let to = (!self.dice.odds(5)).then_some(to);
                self.script.u8(b'c'); self.script.n(at); self.script.b(vertical); self.script.o(to, |b, own| b.i(&[own]));
                let mut asked = instance.clone();
                let done = if to.is_some() { &mut *instance } else { &mut asked }.scroll_to(root, game.all[at], vertical, |_| to, self.told);
                self.result("scroll_to", &done, |d, own| d.o(*own, |d, (range, value)| { d.is(&range); d.n(value) }));
            }
            25 => {
                let place = |dice: &mut Dice| dice.below(game.all.len());
                let pointed = (!self.dice.odds(4)).then(|| (if buttons.is_empty() { place(&mut self.dice) } else { *self.dice.of(buttons) }, self.dice.odds(2)));
                let boxes: Vec<usize> = checks.iter().copied().filter(|_| self.dice.odds(2)).collect();
                self.script.u8(b'x'); self.script.o(pointed, |b, (at, down)| { b.n(at); b.b(down) }); self.script.n(boxes.len()); for at in &boxes { self.script.n(*at) }
                instance.point(pointed.map(|(at, down)| Pointed { path: game.all[at].path.clone(), down }), &boxes.iter().map(|&at| game.all[at].path.clone()).collect::<Vec<_>>());
            }
            26 => { let on = self.dice.odds(2); self.script.u8(b'b'); self.script.b(on); instance.set_size_cornered_buttons(on) }
            27 => { self.script.u8(b'S'); instance.settle_transitions() }
            28 => {
                let at = drawn(&mut self.dice);
                self.script.u8(b'e'); self.script.n(at);
                let (done, plain) = (instance.drawable_extent(root, game.all[at], self.told), native_gui::drawable_extent(game.all[at], self.told, &Bindings::default()));
                self.result("extent", &done, |d, own| d.o(*own, |d, own| d.is(&own)));
                self.result("plain_extent", &plain, |d, own| d.o(*own, |d, own| d.is(&own)));
            }
            29 | 30 => self.points(game, instance),
            31 | 32 => if game.last.as_ref().is_some_and(|own| !own.holders.is_empty()) { self.places(game, instance) } else { self.points(game, instance) },
            _ => self.rows(game, instance, [grids, lists, smooth, plain, buttons, edits]),
        }
    }

    fn control(&mut self, game: &mut Game<'_>, instance: &mut Instance, kinds: &[Vec<usize>], any: &[usize]) {
        let dice = &mut self.dice;
        let from = &kinds[dice.below(kinds.len())];
        let at = if from.is_empty() { any[dice.below(any.len())] } else { from[dice.below(from.len())] };
        let field = dice.below(16);
        let clear = dice.odds(5);
        let mut told = Bytes::default();
        let Ok(own) = instance.control(game.root, game.all[at]) else { return };
        told.b(!clear);
        macro_rules! set { ($field:ident, $value:expr, $put:expr) => {{ if clear { own.$field = None } else { let value = $value; $put(&mut told, value); own.$field = Some(value) } }}; }
        match field {
            0 => set!(frame, dice.between(-2, 8), |b: &mut Bytes, own| b.i(&[own])),
            1 => set!(color, [dice.unit(), dice.unit(), dice.unit(), dice.unit()], |b: &mut Bytes, own: [f32; 4]| b.f(&own)),
            2 => set!(progress, dice.between(-5, 130), |b: &mut Bytes, own| b.i(&[own])),
            3 => set!(texture, Texture { texture: 3_000_000 + dice.below(50), uv: [0.0, dice.unit(), 1.0, 1.0], size: [dice.between(0, 90), dice.between(1, 90)] }, |b: &mut Bytes, own: Texture| { b.picture(own.texture); b.f(&own.uv); b.i(&own.size) }),
            4 => set!(stretch, dice.unit() * 2.0, |b: &mut Bytes, own| b.f(&[own])),
            5 => set!(offset, [dice.between(-30, 30), dice.between(-30, 30)], |b: &mut Bytes, own: [i32; 2]| b.i(&own)),
            6 => set!(rotation, dice.unit() * 7.0 - 3.0, |b: &mut Bytes, own| b.f(&[own])),
            7 => set!(scale, dice.unit() * 2.0, |b: &mut Bytes, own| b.f(&[own])),
            8 => set!(clip, { let (x, y) = (dice.between(-10, 100), dice.between(-10, 100)); [x, y, x + dice.between(0, 200), y + dice.between(0, 200)] }, |b: &mut Bytes, own: [i32; 4]| b.i(&own)),
            9 => set!(caret, dice.below(12), |b: &mut Bytes, own| b.n(own)),
            10 => set!(position, [dice.between(-30, 300), dice.between(-30, 300)], |b: &mut Bytes, own: [i32; 2]| b.i(&own)),
            11 => set!(shield, dice.between(-1, 9), |b: &mut Bytes, own| b.i(&[own])),
            12 => set!(checked, dice.odds(2), |b: &mut Bytes, own| b.b(own)),
            13 => set!(enabled, dice.odds(2), |b: &mut Bytes, own| b.b(own)),
            14 => own.resolved_flags = !clear,
            _ => set!(progress_float, dice.between(-10, 120_000), |b: &mut Bytes, own| b.i(&[own])),
        }
        self.script.u8(b'k'); self.script.n(at); self.script.u8(field as u8); self.script.0.extend(told.0);
    }

    fn points(&mut self, game: &mut Game<'_>, instance: &mut Instance) {
        self.script.u8(b'P');
        if self.dice.odds(4) { game.pointer = PointerState::default(); self.script.b(true) } else { self.script.b(false) }
        game.pointer.new_frame();
        let count = 1 + self.dice.below(4);
        self.script.n(count);
        for index in 0..count {
            let regions = game.last.as_ref().map_or(&[][..], |own| &own.regions);
            let at = if !regions.is_empty() && !self.dice.odds(6) { let own = self.dice.of(regions).rect; [own[0] + own[2] * self.dice.unit(), own[1] + own[3] * self.dice.unit()] } else { [self.dice.unit() * 1500.0, self.dice.unit() * 900.0] };
            let place = (!self.dice.odds(9)).then_some(at);
            let clip = if self.dice.odds(5) { [at[0] + 9.0, at[1] - 3.0] } else { at };
            let (press, last) = (self.dice.odds(2), index + 1 == count);
            let held = press || self.dice.odds(4);
            let step = Step { place: place.map(|at| Place { at, clip }), press, held, order: if last { LAST } else { index } };
            self.script.o(place, |b, own| { b.f(&own); b.f(&clip) }); self.script.b(press); self.script.b(held); self.script.b(last);
            let withdraws = self.dice.odds(12);
            self.script.b(withdraws);
            let mut pointer = game.pointer.begin(instance, step);
            if withdraws { game.pointer.withdraw(); pointer = game.pointer.pointer() }
            for _ in 0..2 {
                let laid = instance.layout_with_regions(game.root, self.told, Some(pointer.clone()), true);
                self.say("pointer", |d| match &laid { Ok(Some(own)) => d.layout(own), Ok(None) => d.raw("hidden"), Err(why) => d.refusals(why) });
                let Ok(Some(laid)) = laid else { break };
                let again = game.pointer.end(&laid);
                let own = &game.pointer;
                self.say("end", |d| {
                    d.b(again); d.b(own.holding()); d.b(own.changing()); d.o(own.highlighted(), |d, own| d.t(own)); d.n(own.sounds().len());
                    for (path, sound, order) in own.sounds() { d.t(path); d.raw(match sound { Sound::Over => "over", Sound::Down => "down", Sound::Up => "up", Sound::Click => "click", Sound::Check => "check", Sound::Uncheck => "uncheck" }); d.b(sound.clicks()); d.n(*order as u32) }
                });
                if !again { break }
                pointer = game.pointer.pointer();
            }
        }
    }

    fn item(&mut self) -> Option<(Vec<u8>, Layout)> {
        for _ in 0..20 {
            let name = self.dice.of(self.items).clone();
            let root = self.guis.template(&name)?;
            let Ok(mut own) = Instance::construct(root, self.viewport, self.told) else { continue };
            own.gui_show(root, root).unwrap();
            if own.tick(root, self.told, Tick { time: 0.0, dt: 0.0 }).is_err() { continue }
            if let Ok(Some(layout)) = own.layout_with_regions(root, self.told, None, true) { return Some((name, layout)) }
        }
        None
    }
    fn places(&mut self, game: &mut Game<'_>, _: &mut Instance) {
        let layout = game.last.clone().unwrap();
        let mut placed: Vec<Vec<Part>> = vec![Vec::new(); layout.holders.len()];
        let mut regions: Vec<Region> = Vec::new();
        let count = 1 + self.dice.below(3);
        let mut told = Bytes::default();
        let mut made = 0;
        for _ in 0..count {
            let Some((name, item)) = self.item() else { continue };
            let at = self.dice.below(layout.holders.len());
            let place = [self.dice.between(-20, 200), self.dice.between(-20, 200)];
            told.n(at); told.t(&name); told.i(&place);
            let mut parts = item.parts.clone();
            let inner = if !item.holders.is_empty() && self.dice.odds(2) { self.item() } else { None };
            told.b(inner.is_some());
            if let Some((name, inner)) = inner {
                let (at, place) = (self.dice.below(item.holders.len()), [self.dice.between(-20, 60), self.dice.between(-20, 60)]);
                told.n(at); told.t(&name); told.i(&place);
                let mut own = vec![Vec::new(); item.holders.len()];
                own[at] = item.holders[at].place(place, &inner);
                parts = item.composed_parts(&own).cloned().collect();
            }
            let holder = &layout.holders[at];
            placed[at].extend(holder.place_parts(place, &parts));
            regions.extend(holder.place_regions(place, &item.regions));
            made += 1;
        }
        self.script.u8(b'O'); self.script.n(made); self.script.0.extend(told.0);
        self.say("composed", |d| { for part in layout.composed_parts(&placed) { d.part(part) } for region in &regions { d.region(region) } });
        let own = |dice: &mut Dice| -> Option<Place> { (!dice.odds(4)).then(|| Place { at: [dice.unit() * 900.0, dice.unit() * 600.0], clip: [dice.unit() * 900.0, dice.unit() * 600.0] }) };
        let input = Input { place: own(&mut self.dice), buttons: (0..3).map(|order| pointer::Button { down: self.dice.odds(2), place: own(&mut self.dice), order }).collect(), held: self.dice.odds(2) };
        let (scale, place, held) = (self.dice.unit() + 0.5, [self.dice.between(-20, 200), self.dice.between(-20, 200)], self.dice.odds(3).then(|| self.dice.below(3) as u32));
        let tell = |b: &mut Bytes, own: Option<Place>| b.o(own, |b, own| { b.f(&own.at); b.f(&own.clip) });
        tell(&mut self.script, input.place); for own in &input.buttons { self.script.b(own.down); tell(&mut self.script, own.place) } self.script.b(input.held);
        self.script.f(&[scale]); self.script.i(&place); self.script.o(held, |b, own| b.u32(own));
        let third = |at: [f32; 2]| if at[0] < 300.0 { Some(0) } else if at[0] < 600.0 { Some(1) } else { None };
        let all = [input.local_at([5.0, 7.0], scale), input.item(&layout.holders[0], place), input.filter(|at| at[1] < 300.0), input.shared(held, third, 1), input.shared(held, third, 2)];
        self.say("inputs", |d| for own in &all { let put = |d: &mut Dump<'_>, own: Option<Place>| d.o(own, |d, own| { d.fs(&own.at); d.fs(&own.clip) }); put(d, own.place); for own in &own.buttons { d.b(own.down); put(d, own.place); d.n(own.order) } d.b(own.held); d.end() });
    }

    fn rows(&mut self, game: &mut Game<'_>, instance: &mut Instance, [grids, lists, smooth, plain, buttons, edits]: [&Vec<usize>; 6]) {
        let bindings = |play: &Self, regions: bool, time: f32| { let mut own = Bindings::default(); own.regions = regions; own.time = time; own.viewport = Some(play.viewport); own };
        let layout = game.last.clone();
        for &at in grids {
            let grid = game.all[at];
            let Some(holder) = layout.as_ref().and_then(|own| own.holders.iter().position(|own| own.path == grid.path)) else { continue };
            let own = &layout.as_ref().unwrap().holders[holder];
            let mut items: Vec<(Vec<u8>, &Element)> = Vec::new();
            for _ in 0..self.dice.below(7) { let name = self.dice.of(self.items).clone(); if let Some(root) = self.guis.template(&name) && container_frame(root, Some(self.viewport)).is_ok() { items.push((name, root)) } }
            let resolved: Vec<([i32; 2], [i32; 2])> = (0..self.dice.below(5)).map(|_| ([self.dice.between(-50, 400), self.dice.between(-50, 400)], [self.dice.between(0, 200), self.dice.between(0, 200)])).collect();
            let set = self.dice.odds(3).then(|| [self.dice.between(-50, 50), self.dice.between(0, 90)]);
            let shown = self.dice.between(1, 4);
            self.script.u8(b'G'); self.script.n(at); self.script.n(holder);
            self.script.n(items.len()); for (name, _) in &items { self.script.t(name) }
            self.script.n(resolved.len()); for (at, size) in &resolved { self.script.i(at); self.script.i(size) }
            self.script.o(set, |b, own| b.i(&own)); self.script.i(&[shown]);
            let grown = |d: &mut Dump<'_>, own: &native_gui::GridLayout| { d.is(&own.origin); d.is(&own.relaid); d.is(&own.extent); for own in &own.items { d.is(own) } for own in own.places() { d.is(&own) } };
            let roots: Vec<&Element> = items.iter().map(|(_, own)| *own).collect();
            let done = instance.finalize_grid_resolved(game.root, grid, own, &resolved);
            self.result("resolved", &done, grown);
            let done = instance.finalize_grid(game.root, grid, own, &roots);
            self.result("grid", &done, grown);
            let slotted = native_gui::finalize_grid_positions(grid, own.content, self.viewport, roots.iter().enumerate().map(|(at, own)| (*own, [at as i32 * 2, 3 - at as i32])), set).map_err(|why| vec![why]);
            self.result("slotted", &slotted, grown);
            if let Ok(mut own_layout) = done { let _ = native_gui::overlap_trait_row(grid, own.content, &mut own_layout, shown); self.say("overlap", |d| grown(d, &own_layout)) }
            let slots = native_gui::grid_slots(grid, own.content, 9, set);
            self.say("slots", |d| match &slots { Ok(own) => for own in own { d.is(own) }, Err(why) => d.t(why) });
            if let Ok(placer) = GridPositioner::new(grid, own.content, set) { self.say("placer", |d| { d.is(&placer.origin()); d.is(&placer.place_slot([2, 1], [7, -7])) }) } else { self.say("placer", |d| d.raw("!")) }
        }
        for &at in lists.iter().chain(smooth) {
            let tall = if self.dice.odds(3) { 900 } else { 60 };
            let sizes: Vec<[i32; 2]> = (0..self.dice.below(30)).map(|_| [self.dice.between(1, 300), self.dice.between(0, tall)]).collect();
            let (regions, time) = (self.dice.odds(2), self.dice.unit());
            let current = self.dice.odds(2).then(|| self.dice.unit() * 700.0 - 20.0);
            let (count, first, last) = (self.dice.below(60), self.dice.below(40), self.dice.below(60));
            let size = [self.dice.between(1, 300), self.dice.between(0, tall)];
            self.script.u8(b'R'); self.script.n(at); self.script.n(sizes.len()); for own in &sizes { self.script.i(own) } self.script.b(regions); self.script.f(&[time]); self.script.o(current, |b, own| b.f(&[own])); self.script.n(count); self.script.n(first); self.script.n(last); self.script.i(&size);
            let own = bindings(self, regions, time);
            let put = |d: &mut Dump<'_>, own: &widgets::ListBoxRows| {
                d.n(own.places.len()); for own in &own.places { d.o(*own, |d, own| d.is(&own)) } d.n(own.range); d.is(&own.rect); d.n(own.page); d.end();
                for own in &own.scrollbar { d.part(own) }
                for (control, region) in &own.controls { match control { widgets::ListControl::Step(own) => { d.raw("step"); d.n(own) } widgets::ListControl::Track => d.raw("track"), widgets::ListControl::Thumb(own) => { d.raw("thumb"); d.b(own.vertical); d.n(own.travel); d.n(own.thumb) } } d.region(region) }
                d.diagnostics(&own.diagnostics);
            };
            let done = widgets::list_box_rows(game.all[at], &sizes, current, self.told, &own);
            self.result("rows", &done, put);
            let done = widgets::list_box_uniform_rows(game.all[at], size, count, first..last, current, self.told, &own);
            self.result("uniform", &done, put);
        }
        for &at in plain {
            let (parent, entry, count) = ([self.dice.between(0, 900), self.dice.between(0, 900)], [self.dice.between(1, 200), self.dice.between(1, 200)], self.dice.below(12));
            let set = self.dice.odds(3).then(|| [self.dice.between(-50, 50), self.dice.between(0, 90)]);
            self.script.u8(b'a'); self.script.n(at); self.script.i(&parent); self.script.i(&entry); self.script.n(count); self.script.o(set, |b, own| b.i(&own));
            let done = native_gui::list_places(game.all[at], parent, entry, count, set);
            self.say("list", |d| match &done { Ok(own) => for (at, place) in own { d.n(at); d.is(place) }, Err(why) => d.t(why) });
        }
        for &at in buttons.iter().take(6) {
            let down = [None, Some(true), Some(false)][self.dice.below(3)];
            let (since, time, frame) = (self.dice.unit(), self.dice.unit() * 3.0, self.dice.odds(2).then(|| self.dice.between(0, 5)));
            let sprite = self.dice.odds(3).then(|| self.dice.of(self.sprites).clone());
            self.script.u8(b'B'); self.script.n(at); self.script.u8(match down { None => 0, Some(true) => 1, Some(false) => 2 }); self.script.f(&[since, time]); self.script.o(frame, |b, own| b.i(&[own])); self.script.o(sprite.as_ref(), |b, own| b.t(own));
            let mut own = bindings(self, false, time);
            let bound = own.bind(game.all[at]);
            bound.frame = frame;
            bound.sprite = sprite;
            let done = native_gui::pointed_button(game.root, game.all[at], self.told, own, down, since);
            self.say("button", |d| match &done { Ok(own) => d.layout(own), Err(why) => d.refusals(why) });
        }
        for &at in edits {
            let text = control_text(&mut self.dice).replace(|own: char| own < ' ', "");
            let (origin, parent, point) = ([self.dice.between(0, 90), 7], [self.dice.between(0, 900), self.dice.between(0, 700)], [self.dice.between(0, 400), self.dice.between(0, 100)]);
            self.script.u8(b'E'); self.script.n(at); self.script.t(&text); self.script.i(&origin); self.script.i(&parent); self.script.i(&point);
            let done = widgets::edit_caret_at(self.told, game.all[at], &text, origin, parent, point).map_err(|why| vec![why]);
            self.result("caret", &done, |d, own| d.n(*own));
        }
    }

    pub fn tooltips(&mut self) {
        self.begin(b'T', b"tooltips");
        self.script.n(60);
        for at in 0..60 {
            let (text, time, flags) = (if at == 0 { String::new() } else { control_text(&mut self.dice) }, self.dice.unit() * 5.0, self.dice.odds(2));
            self.script.t(&text); self.script.f(&[time]); self.script.b(flags);
            let done = text_sprites::tooltip(self.told, &text, time, flags);
            self.say("tooltip", |d| match &done { Ok(own) => d.layout(own), Err(why) => d.refusals(why) });
        }
    }

    pub fn numbers(&mut self, loaded: &[(&str, String)]) {
        self.begin(b'N', b"numbers");
        for (what, text) in loaded { self.line(what, text.clone()) }
        let failures: Vec<_> = self.guis.refusals();
        self.say("failures", |d| for (file, own) in &failures { d.t(file); d.t(&own.path); d.t(own.to_string()); d.end() });
        let assets = native_gui::Assets::from_localisation(self.told.localisation());
        self.say("icons", |d| { d.n(assets.sprites.len()); for own in &assets.sprites { d.t(own) } });
        self.script.n(3000);
        for _ in 0..3000 {
            let (share, steps) = (if self.dice.odds(20) { f32::NAN } else { self.dice.unit() * 1.4 - 0.2 }, self.dice.between(-3, 300));
            let (from, to, parent, own) = (self.dice.below(9) as i32, self.dice.below(9) as i32, [self.dice.between(-9, 900), self.dice.between(0, 900)], [self.dice.between(-9, 900), self.dice.between(0, 900)]);
            self.script.f(&[share]); self.script.i(&[steps, from, to]); self.script.i(&parent); self.script.i(&own);
            let sides = |value: i32| native::Orientation::from_value(value).unwrap_or(native::Orientation::UpperLeft);
            let (done, anchor, control) = (native_gui::normalized_progress_value(share, steps), native_gui::compute_anchor(sides(from), sides(to), parent, own), native_gui::control_anchor(sides(from), parent));
            self.say("numbers", |d| { d.n(done); d.is(&anchor); d.is(&control) });
        }
        for build in [None, Some(""), Some("Title v1.20.2.1.0f3f"), Some("1.20.2.1.0F3F"), Some(" v1.19.5.0.c184 "), Some("v1.19.5.0.c185"), Some("Operation Postern v1.20.2.1.0f3f v1.0")] {
            for kind in POOLS { let own = kind.initial_for_build(build); self.say("initial", |d| { d.raw(kind.name()); d.n(kind.initial()); match own { Ok(own) => d.n(own), Err(why) => d.t(why) } }) }
        }
    }

    pub fn pool(&mut self, name: &[u8], kind: usize) {
        let Some(root) = self.guis.template(name) else { return };
        let all = dump::elements(root);
        let texts: Vec<usize> = (0..all.len()).filter(|&at| matches!(all[at].kind, Kind::TextBox | Kind::Button)).collect();
        let icons: Vec<usize> = (0..all.len()).filter(|&at| matches!(all[at].kind, Kind::Icon | Kind::Button)).collect();
        let Ok(mut pool) = Pool::<u32>::new(root, self.viewport, POOLS[kind], Box::new(|own, root| own.set_opacity(root, root, 0.75, false)), self.told) else { return };
        self.begin(b'Q', name);
        self.script.u8(kind as u8);
        let initial = POOLS[kind].initial();
        let owners = initial * 5 / 4;
        let mut time = 0.0f32;
        for step in 0..self.steps * 3 {
            let some = |dice: &mut Dice, pool: &Pool<u32>| -> Option<(u32, SlotId)> { let live: Vec<_> = pool.live().map(|(own, slot, _)| (*own, slot)).collect(); if live.is_empty() { None } else { Some(*dice.of(&live)) } };
            match self.dice.below(14) {
                0..=2 => {
                    let (first, count) = (self.dice.below(owners) as u32, if self.dice.odds(6) { owners as u32 } else { self.dice.below(12) as u32 });
                    self.script.u8(b'q'); self.script.u32(first); self.script.u32(count);
                    let made: Vec<Option<usize>> = (first..first + count).map(|own| pool.request(own).map(SlotId::index)).collect();
                    self.say("request", |d| for own in made { d.o(own, |d, own| d.n(own)) });
                }
                3 => { let owner = self.dice.below(owners) as u32; self.script.u8(b'e'); self.script.u32(owner); let held = pool.erase(root, &owner).unwrap(); self.say("erase", |d| d.held(&held)) }
                4..=6 => {
                    let salt = self.dice.below(1000) as u32;
                    self.script.u8(b'u'); self.script.u32(salt);
                    let pass = pool.update(root, |own, instance| match own.wrapping_mul(7).wrapping_add(salt) % 9 { 0 => Admission::Empty, 1 => Admission::Outside, 2 => Admission::Inside(instance.position()), _ => Admission::Inside([(own * 13 % 700) as i32 - 30, (salt % 300) as i32]) }).unwrap();
                    self.say("update", |d| { for (own, slot) in &pass.updated { d.n(own); d.n(slot.index()) } d.end(); for own in &pass.erased { d.n(own.owner); d.n(own.slot.index()); d.held(&own.held) } });
                }
                7 if self.dice.odds(2) => {
                    let dt = *self.dice.of(&[0.016f32, 0.2, 3.0]); time += dt; self.script.u8(b'T'); self.script.f(&[time, dt]);
                    pool.tick_clocks(root, self.told, Tick { time, dt }).unwrap();
                    let mut order: Vec<_> = pool.registrations().collect();
                    order.sort_by_key(|own| std::cmp::Reverse(own.0));
                    for (_, slot) in order { pool.tick_transitions_of(root, slot).unwrap() }
                    pool.tick_draws(root, self.told).unwrap();
                }
                7 => { let dt = *self.dice.of(&[0.016f32, 0.2, 3.0]); time += dt; self.script.u8(b't'); self.script.f(&[time, dt]); pool.tick(root, self.told, Tick { time, dt }).unwrap() }
                8 => {
                    let dt = *self.dice.of(&[0.016f32, 0.2, 3.0]); time += dt;
                    let mut slots: Vec<SlotId> = pool.active_slots().collect();
                    self.script.u8(b'a'); self.script.f(&[time, dt]);
                    pool.tick_slots(root, self.told, Tick { time, dt }, &mut slots).unwrap();
                    self.say("slots", |d| for own in &slots { d.n(own.index()) });
                }
                9 => if let Some((_, slot)) = some(&mut self.dice, &pool) && !texts.is_empty() {
                    let (at, text) = (*self.dice.of(&texts), control_text(&mut self.dice));
                    self.script.u8(b'x'); self.script.n(slot.index()); self.script.n(at); self.script.t(&text);
                    pool.get(slot).unwrap().set_text(root, all[at], &text, self.told).unwrap();
                },
                10 => if let Some((_, slot)) = some(&mut self.dice, &pool) && !icons.is_empty() {
                    let (at, frame) = (*self.dice.of(&icons), self.dice.between(0, 6));
                    self.script.u8(b'f'); self.script.n(slot.index()); self.script.n(at); self.script.i(&[frame]);
                    pool.get(slot).unwrap().control(root, all[at]).unwrap().frame = Some(frame);
                },
                11 => if let Some((_, slot)) = some(&mut self.dice, &pool) {
                    let (part, what) = (*self.dice.of(&["name", "strength", "flag"]), self.dice.below(6));
                    self.script.u8(b'r'); self.script.n(slot.index()); self.script.t(part); self.script.u8(what as u8);
                    match what { 0 => pool.refuse(slot, Unknown::Update, format!("no {part}").into()), 1 => pool.refuse(slot, Unknown::Part(part), format!("no {part} at all").into()), 2 => pool.refuse(slot, Unknown::UntilRebuilt, "never".into()), 3 => pool.known(slot, part), 4 => pool.rewrote(slot, Rewrote::Part(part)), _ => pool.rewrote(slot, Rewrote::Update) }
                },
                _ => {}
            }
            if step % 4 == 3 {
                self.script.u8(b's');
                let grown = pool.take_diagnostics();
                self.say("pool", |d| {
                    for (own, slot, instance) in pool.live() { d.n(own); d.n(slot.index()); d.is(&instance.position()); d.f(instance.opacity()); d.b(instance.drawn()); d.b(instance.active()); d.b(instance.idle()) }
                    d.end();
                    for own in pool.visible() { d.n(own.owner); d.n(own.slot.index()); d.o(own.withheld, |d, own| d.t(own)) }
                    d.end();
                    for own in pool.active_slots() { d.n(own.index()) }
                    d.b(pool.tick_due()); d.b(pool.active()); d.o(pool.retry(), |d, own| { d.t(own.name); d.n(own.requests); d.n(own.rounds) }); d.end(); d.diagnostics(&grown);
                });
                if let Some((_, slot)) = some(&mut self.dice, &pool) {
                    self.script.b(true); self.script.n(slot.index());
                    let laid = pool.instance(slot).unwrap().layout_kept_arc_flagged(root, self.told, true, 0, None);
                    self.say("slot", |d| match &laid { Ok(Some(own)) => d.layout(own), Ok(None) => d.raw("hidden"), Err(why) => d.refusals(why) });
                } else { self.script.b(false) }
            }
        }
        self.script.u8(0);
    }
}

pub const POOLS: [MapIconPool; 20] = [MapIconPool::AirBase, MapIconPool::AirMission, MapIconPool::RocketSite, MapIconPool::GunEmplacement, MapIconPool::Radar, MapIconPool::StrategicLocation, MapIconPool::Base, MapIconPool::Combat, MapIconPool::CombatResults, MapIconPool::Mission, MapIconPool::Label, MapIconPool::Capital, MapIconPool::Raid, MapIconPool::Ping, MapIconPool::Facility, MapIconPool::Headquarter, MapIconPool::LandCombat, MapIconPool::AdjacencyRule, MapIconPool::Resource, MapIconPool::Occupation];

struct Game<'e> { root: &'e Element, all: &'e [&'e Element], last: Option<Layout>, pointer: PointerState, time: f32 }

use std::sync::atomic::{AtomicU64, Ordering};
use crate::fit::{Ruled, a_colour, a_name, an_entry, looks};
use crate::p::{Draws, p};
use crate::value::{form, recorded, said};
use crate::words::{a_phrase, a_scope};
use scene_marks::motion::Decimal;
use scene_marks::{ArtId, ArtSize, Color, Fades, Key, Point, Rect, Scene, Wave};
use scene_style::{ColourRole, FamilyStyles, Mode, Theme, Tokens, TypeRole};
use std::fmt::Write as _;
use std::sync::Arc;
use widget_core::art::{ArtAtlas, ArtLook};
use widget_core::body::{Action, Block, Body, StateText};
use widget_core::ctx::Ctx;
use widget_core::date_chip;
use widget_core::flag::Tone;
use widget_core::frame::{self, Foot, FootContent, KeyStop, Lights};
use widget_core::icons::Icon;
use widget_core::legend_at::LegendAt;
use widget_core::out::Out;
use widget_core::states::{self, HeldLook, Lit, Nothing};
use widget_core::paint::Swatch;
use widget_core::{Art, CountryChip, Drill, Expand, Exported, FrameContent, FrameControl, Paint, TimeChip, ViewSwitch, art, icons, paint};

pub struct Pictures;
pub static CAME: AtomicU64 = AtomicU64::new(0);
pub static CHANGED: AtomicU64 = AtomicU64::new(0);
const SIZES: [ArtSize; 4] = [[82, 52], [24, 24], [10, 40], [200, 30]];
const LIGHT: [f32; 5] = [0.0, 0.02, 0.2, 0.55, 0.98];
fn number(handle: &str) -> Option<u32> {
    handle.rsplit_once('p').and_then(|(_, n)| n.parse().ok())
}
impl ArtAtlas for Pictures {
    fn sprite(&self, handle: &str, _: ArtSize) -> Option<ArtId> {
        number(handle).filter(|&n| n != 9 || CAME.load(Ordering::Relaxed) % 2 == 1).map(ArtId)
    }
    fn revision(&self) -> u64 {
        CAME.load(Ordering::Relaxed)
    }
    fn invalidation_revision(&self) -> u64 {
        CHANGED.load(Ordering::Relaxed)
    }
    fn placeholder(&self, sprite: ArtId) -> bool {
        sprite.0 == 8
    }
    fn look(&self, sprite: ArtId) -> Option<ArtLook> {
        let n = sprite.0;
        let size = SIZES[n as usize % 4];
        (n != 7).then(|| ArtLook { size, luminance: LIGHT[n as usize % 5], opaque: n % 3 == 0, content: [n, n / 2, size[0] - n, size[1] - 1] })
    }
}
pub fn an_art(d: &mut Draws) -> Art {
    let n = d.below(24);
    match d.below(6) {
        0 => Art::missing("abc", "gone"),
        1 => Art::missing("abcdefgh", "Flag Not Recorded"),
        2 | 3 => Art::new(format!("flag-chain/1/p{n}"), "GER"),
        _ => Art::new(format!("p{n}"), if d.one_in(3) { "" } else { "ab" }),
    }
}
pub fn a_box(d: &mut Draws) -> Rect {
    let (x, y) = (d.below(400) as f32 / 4.0, d.below(400) as f32 / 8.0);
    let (w, h) = (2.0 + d.below(300) as f32 / 4.0, 2.0 + d.below(300) as f32 / 4.0);
    Rect::from_size(x, y, w, h)
}
fn an_icon(d: &mut Draws) -> Icon {
    Icon::ALL[d.below(Icon::ALL.len() as u64) as usize]
}

pub type Out0 = Out<()>;
struct Sum(u64);
impl Sum {
    fn words(&mut self, words: &[u32]) {
        for &w in words {
            self.0 = (self.0 ^ u64::from(w)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}
pub fn rect_text(r: Rect) -> String {
    r.to_array().map(|v| p(&v)).join(" ")
}
pub fn sheet(out: &mut String, made: Out0) {
    let (build, picture) = made.finish();
    for hit in &build.hits {
        writeln!(out, " h {} {} {} {} {}", hit.key.0, rect_text(hit.rect.from), rect_text(hit.rect.to), hit.slot, hit.clip).unwrap();
    }
    let mut asked: Vec<String> = Vec::new();
    for (handle, size) in &picture.wants.art {
        let said = format!("{handle} {} {}", size[0], size[1]);
        if number(handle) == Some(9) && *size != [1, 1] && !asked.contains(&said) {
            asked.push(said);
        }
    }
    writeln!(out, " a {} {}", asked.join(","), !picture.wants.art.is_empty()).unwrap();
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    for pulse in &picture.pulses {
        scene.set_wave(pulse.key, Some(Wave::between(pulse.low, pulse.high, pulse.period).phased(pulse.phase)));
        writeln!(out, " p {} {} {} {} {} {}", pulse.key.0, p(&pulse.low), p(&pulse.high), p(&pulse.period), p(&pulse.phase), pulse.only_playing).unwrap();
    }
    for (m, s) in scene.draw_iter() {
        let mut sum = Sum(0xcbf2_9ce4_8422_2325);
        sum.words(bytemuck::cast_slice(&[m]));
        sum.words(bytemuck::cast_slice(&[s]));
        writeln!(out, " m {} {} {} {} {:x} {:x}", m.kind, m.flags, p(&m.a[0]), p(&m.a[1]), m.color, sum.0).unwrap();
    }
    for n in scene.semantics() {
        writeln!(out, " n {} {:?} {} {} {} {} {} {}", n.key.0, n.role, rect_text(n.bounds), p(&n.name), p(&n.label), p(&n.value.map(|v| (v.printed, v.spoken))), p(&n.hour), p(&n.parent.map(|at| at.0))).unwrap();
    }
    writeln!(out, " s {} {}", scene.mark_count(), scene.faults()).unwrap();
}
pub struct Look {
    pub tokens: Tokens,
    pub styles: FamilyStyles,
}
pub fn all_looks() -> Vec<Look> {
    looks().into_iter().map(|(tokens, styles)| Look { tokens, styles }).collect()
}
pub fn cx(look: &Look) -> Ctx<'_> {
    Ctx::new(&look.tokens, &look.styles, &Ruled, 0).with_art(&Pictures)
}
pub fn begun(d: &mut Draws) -> Out0 {
    let mut made = Out0::new();
    match d.below(3) {
        0 => {}
        1 => made.begin_body(1.0),
        _ => made.begin_body(0.4),
    }
    made
}

pub fn icon_marks(d: &mut Draws, out: &mut String) {
    for &icon in Icon::ALL {
        for _ in 0..3 {
            let (rect, colour) = (a_box(d), a_colour(d));
            let mut made = Out0::new();
            icons::draw(&mut made, Key::of("icon"), rect, icon, colour);
            writeln!(out, "icon {}", icon.name()).unwrap();
            sheet(out, made);
        }
    }
}

pub fn pictures(d: &mut Draws, out: &mut String) {
    let looks = all_looks();
    for _ in 0..12000 {
        let cx = cx(&looks[d.below(2) as usize]);
        let (rect, art) = (a_box(d), an_art(d));
        let key = Key::of("art");
        let mut made = begun(d);
        let radius = d.below(40) as f32 / 4.0;
        let kind = d.below(9);
        write!(out, "picture {kind} {} {} {} ", p(&art::unshown(&art, &cx).map(|x| x.to_string())), art::missing(&art, &cx), p(&art::fitted(rect, &art, &cx).map(|r| (r.x0, r.y0, r.x1)))).unwrap();
        match kind {
            0 => art::art(&mut made, key, rect, &art, radius, &cx),
            1 => {
                let grey = d.below(5) as f32 / 4.0;
                art::art_toned(&mut made, key, rect, &art, radius, Tone { grey, opacity: d.below(5) as f32 / 4.0 }, &cx);
            }
            2 => write!(out, "{}", art::trimmed_icon(&mut made, key, rect, &art, d.below(5) as f32 / 4.0, &cx)).unwrap(),
            3 => art::flag(&mut made, key, rect, &art, &cx),
            4 => art::flag_alone(&mut made, key, rect, &art, &cx),
            5 => art::plated(&mut made, key, rect, &art, &cx),
            6 => art::emblem(&mut made, key, rect, &art, &cx),
            7 => art::stand_in(&mut made, key, rect, &cx),
            _ => art::not_recorded(&mut made, key, rect, &cx),
        }
        out.push('\n');
        sheet(out, made);
    }
}

const PATTERNS: [widget_core::tooltip::Pattern; 10] = {
    use widget_core::tooltip::Pattern::*;
    [Solid, Hatched, Striped, Outlined, Words, Stroke, Dashed, Missing, MissingCell, Dot]
};
fn a_role(d: &mut Draws) -> ColourRole {
    ColourRole::ALL[d.below(97) as usize]
}
fn a_paint(d: &mut Draws) -> Paint {
    match d.below(3) {
        0 => Paint::Recorded(Color(a_colour(d).0 | 0xff00_0000)),
        1 => Paint::Role(a_role(d)),
        _ => Paint::Series(d.below(40) as u8),
    }
}
pub fn signs(d: &mut Draws, out: &mut String) {
    let looks = all_looks();
    for _ in 0..16000 {
        let cx = cx(&looks[d.below(2) as usize]);
        let rect = a_box(d);
        let key = Key::of("sign");
        let mut made = begun(d);
        let on = d.one_in(2);
        let kind = d.below(13);
        write!(out, "sign {kind} ").unwrap();
        match kind {
            0 => paint::lift_plate(&mut made, key, rect, &cx),
            1 => {
                let (up, down) = (Key::of("up"), Key::of("down"));
                let hidden = scene_marks::Transform::IDENTITY.with_opacity(0.0);
                made.b.slot(up, hidden);
                made.b.slot(down, hidden);
                paint::rank_cues(&mut made, key, (up, down), rect, &cx);
            }
            2 => {
                let ink = a_colour(d);
                paint::triangle(&mut made, key, rect, on, ink);
            }
            3 => paint::sort_arrow(&mut made, key, Point::new(rect.x0, rect.y0), on, &cx),
            4 => paint::sort_cue(&mut made, key, Point::new(rect.x0, rect.y0), on, &cx),
            5 => {
                let (line, _) = paint::rank_gap((rect.x0, rect.x1), rect.height(), on, &cx);
                write!(out, "{} {}", rect_text(line), p(&paint::drill_cue_width(&cx))).unwrap();
            }
            6 => {
                let role = a_role(d);
                let within = Key::of("body");
                if made.b.slot_transform(within).is_none() {
                    made.b.slot(within, scene_marks::Transform::IDENTITY);
                }
                let slot = made.b.select_slot(within);
                paint::hover_band(&mut made, key, (within, slot), rect, role, &cx);
                made.b.rect(key.child("behind"), rect, &scene_marks::RectStyle::fill(Color(0xff)));
            }
            7 => {
                paint::hover_still(&mut made, key, &cx);
                paint::band(&mut made, key, rect, ColourRole::Accent, &cx);
                made.still();
                paint::focus_ring(&mut made, key.child("focus"), rect, &cx);
            }
            8 => {
                let ink = a_colour(d);
                paint::strike(&mut made, key, (rect.x0, rect.x1), (rect.y0, rect.height()), ink, &cx);
            }
            9 => {
                let label = widget_core::format::Formatted { drawn: a_name(d), ..widget_core::fact::printed(&widget_core::Value::Zero, &widget_core::Format::Integer) };
                let place = paint::missing(&mut made, key, rect, &label, on, &cx);
                write!(out, "{}", rect_text(place)).unwrap();
            }
            10 => {
                let line = cx.shape(&a_name(d), TypeRole::Body, None);
                let ink = a_colour(d);
                let place = paint::text_at(&mut made, key, &line, rect.x0, (rect.y0, rect.height()), ink);
                write!(out, "{}", rect_text(place)).unwrap();
            }
            11 => {
                let paint = a_paint(d);
                write!(out, "{:x}", paint::softened(paint, on, &cx).0).unwrap();
            }
            _ => {
                let pattern = PATTERNS[d.below(10) as usize];
                let sample = if on { Swatch::Paint(a_paint(d), pattern) } else { Swatch::Legend(if d.one_in(4) { cx.ink(cx.styles.missing.hatch_ground) } else { a_colour(d) }, pattern) };
                paint::draw_swatch(&mut made.b, key, rect, sample, 3.0, &cx);
            }
        }
        out.push('\n');
        sheet(out, made);
    }
}

pub fn legend_marks(d: &mut Draws, out: &mut String) {
    let looks = all_looks();
    for _ in 0..5000 {
        let cx = cx(&looks[d.below(2) as usize]);
        let n = d.below(8) as usize;
        let mut entries: Vec<paint::LegendEntry> = (0..n).map(|n| an_entry(d, n)).collect();
        for entry in &mut entries {
            if d.one_in(2) {
                entry.art = Some(an_art(d));
            }
            entry.pattern = PATTERNS[d.below(10) as usize];
        }
        let at = [LegendAt::Top, LegendAt::Bottom, LegendAt::Side][d.below(3) as usize];
        let (width, height) = (d.below(500) as f32, d.below(120) as f32);
        let note = d.one_in(3).then_some("in thousands");
        let body = Rect::new(10.0, 20.0, 10.0 + width, 20.0 + height);
        let open = d.one_in(5);
        let shown = paint::legend_fold(entries, width, paint::Fold { lines: 1 + d.below(3) as usize, open }, None, note, at, &cx);
        let mut made = begun(d);
        paint::legend_at(&mut made, Key::of("legend"), body, &shown, note, at, &cx);
        writeln!(out, "legend {}", shown.len()).unwrap();
        sheet(out, made);
    }
}

fn unknown(d: &mut Draws) -> Body {
    crate::body::any(d)
}
const STATE_SIZES: [(f32, f32); 7] = [(120.0, 60.0), (260.0, 140.0), (420.0, 260.0), (640.0, 420.0), (1100.0, 700.0), (30.0, 400.0), (300.0, 20.0)];
pub fn state_marks(d: &mut Draws, out: &mut String) {
    let looks = all_looks();
    for case in 0..9000 {
        let look = &looks[d.below(2) as usize];
        let cx = cx(look);
        let (width, height) = STATE_SIZES[d.below(7) as usize];
        let (x, y) = (d.below(9) as f32 / 4.0, d.below(60) as f32);
        let rect = Rect::from_size(x, y, width, height);
        let body = unknown(d);
        let mut text = body.text(&crate::body::a_subject(d));
        if d.one_in(3) {
            text = StateText { title: d.maybe(a_name), detail: d.maybe(a_name), actions: d.many(3, crate::body::action), alert: d.one_in(2) };
            text.actions.dedup_by(|a, b| a.label() == b.label());
        }
        let mut made = begun(d);
        made.lit = match d.below(3) {
            0 => None,
            _ => text.actions.first().map(|action| Lit { action: action.clone(), pressed: d.one_in(2) }),
        };
        made.subject = d.maybe(an_icon);
        if case % 9 == 0 {
            let empty = widget_core::body::Empty { label: Arc::from(a_name(d)), pick: d.maybe(crate::body::pick) };
            let empty = d.maybe(|_| empty);
            let ranked = d.one_in(2);
            made.lit = None;
            states::nothing("family", 60_759_400, &Nothing::of(empty.as_ref(), ranked), rect, &cx, &mut made);
        } else {
            states::marks(&body, &text, rect, &cx, &mut made);
        }
        let held = states::held_look(d.below(4000) as f32 / 1000.0, d.one_in(2), &look.styles.frame);
        writeln!(out, "state {} {} {} {}", body.kind().name(), held.spinner, held.dimmed, p(&states::opacity(&Body::Held { since: 4 }, held, &cx))).unwrap();
        sheet(out, made);
    }
    let _ = (HeldLook::default(), Block::Choose, Action::ChangeTime);
}

fn chip_text(x: &date_chip::DateChip) -> String {
    format!("{} {}", x.date.label, rect_text(x.rect))
}
pub fn date_marks(d: &mut Draws, out: &mut String) {
    let looks = all_looks();
    for _ in 0..6000 {
        let look = &looks[d.below(2) as usize];
        let cx = cx(look);
        let hour = if d.one_in(9) { d.int() } else { d.hour() };
        let year = !d.one_in(4);
        let x = d.below(4000) as f32 / 8.0;
        let left = d.below(100) as f32 / 4.0;
        let room = Rect::new(left, 10.25, left + d.below(500) as f32, 40.0);
        let spans: Vec<(f32, f32)> = d.many(3, |d| {
            let a = d.below(500) as f32;
            (a, a + d.below(120) as f32)
        });
        let chip = date_chip::place(hour, year, x, room, None, &cx);
        let after = date_chip::place_after(hour, year, x, room, None, &cx);
        let clear = date_chip::place_clear(hour, year, x, room, None, &spans, &cx);
        let hover = date_chip::place(hour, year, x + 60.0, room, Some(&chip), &cx);
        writeln!(out, "chip {} | {} | {} | {} {}", chip_text(&chip), chip_text(&after), clear.as_ref().map_or("-".to_owned(), chip_text), chip.clear_of(Some(&hover), &cx), chip.clear_of(None, &cx)).unwrap();
        let mut made = begun(d);
        date_chip::marks(Key::of("one"), &chip, date_chip::Look::Playhead, &cx, &mut made);
        date_chip::marks(Key::of("two"), clear.as_ref().unwrap_or(&after), date_chip::Look::Hover, &cx, &mut made);
        let picture = Rect::new(0.0, 0.0, 300.0 + x, 200.5);
        states::date_stamp(hour, picture, d.one_in(2), &cx, &mut made);
        writeln!(out, "band {}", p(&states::date_stamp_band(&look.tokens, &look.styles))).unwrap();
        sheet(out, made);
    }
}

pub fn ticks(d: &mut Draws, out: &mut String) {
    for _ in 0..30000 {
        let format = form(d);
        let ticks: Vec<Decimal> = if d.one_in(2) {
            let step = [1, 2, 25, 5, 10, 250_000, 1_500_000][d.below(7) as usize];
            let scale = d.below(5) as u8;
            let first = d.below(9) as i128 - 4;
            (0..d.below(9) as i128).map(|n| Decimal { units: (first + n) * step, scale }).collect()
        } else {
            d.many(5, |d| {
                let units = i128::from(d.amount());
                Decimal { units, scale: d.below(40) as u8 }
            })
        };
        writeln!(out, "ticks {}", paint::tick_labels(&ticks, &format).join("|")).unwrap();
    }
}

fn maybe(d: &mut Draws) -> Option<String> {
    d.maybe(a_name)
}
pub fn a_drill(d: &mut Draws) -> Drill {
    Drill { title: maybe(d), suffix: said(d), parent: maybe(d), path: d.many(5, a_name) }
}
fn a_time(d: &mut Draws) -> TimeChip {
    let hour = if d.one_in(12) { 7 } else { d.hour() };
    let end = hour + d.below(20000) as i32;
    let time = match d.below(10) {
        0 | 1 => TimeChip::Live { playing: true },
        2 => TimeChip::Live { playing: false },
        3 => TimeChip::Campaign,
        4 => TimeChip::Pinned { hour: Some(hour) },
        5 => TimeChip::Pinned { hour: None },
        6 => TimeChip::Range { span: Some((hour, end)) },
        7 => TimeChip::Held { hour },
        8 => TimeChip::Range { span: None },
        _ => TimeChip::Reading { hour, spinner: d.one_in(2) },
    };
    if d.one_in(4) { time.as_static() } else { time }
}
const TITLES: [&str; 5] = ["Fuel", "Production Lines", "Equipment In The Field", "", "Losses By Country And Year"];
pub fn a_frame(d: &mut Draws) -> FrameContent {
    let title = TITLES[d.below(5) as usize].to_owned();
    let short = d.one_in(3).then(|| "Short".to_owned());
    let icon = match d.below(4) {
        0 => None,
        1 => Some(an_art(d)),
        _ => {
            let icon = an_icon(d);
            Some(Art::new(format!("icon:{}", icon.name()), icon.name()))
        }
    };
    let icon_ink = d.one_in(5).then(|| a_colour(d));
    let summary = d.one_in(3).then(|| a_name(d));
    let country = d.maybe(|d| {
        let label = a_name(d);
        let art = match d.below(4) {
            0 => None,
            1 => Some(Art::new("icon:globe", "globe")),
            _ => Some(an_art(d)),
        };
        let count = d.one_in(3).then(|| d.below(40) as u32);
        let shown = d.one_in(3).then(|| d.below(40) as u32);
        CountryChip { label, art, count, shown, pinned: d.one_in(3) }
    });
    let views = d.maybe(|d| {
        let choices = d.many(4, a_name);
        let current = d.below(4) as u16;
        ViewSwitch { label: "View".to_owned(), ids: ["a", "b", "c", "d"].into_iter().take(choices.len()).collect(), choices, current, icon: an_icon(d) }
    });
    let time = d.maybe(a_time);
    let window = d.one_in(5).then(|| ["Last 30 Days", ""][d.below(2) as usize].to_owned());
    let measure = d.maybe(|d| if d.one_in(5) { "All".to_owned() } else { a_name(d) });
    let measure_flag = d.one_in(5).then(|| an_art(d));
    let back = d.one_in(3).then(|| a_drill(d));
    let expand = d.one_in(2).then(|| if d.one_in(2) { Expand::Expand } else { Expand::Restore });
    let exported = d.one_in(8).then(|| {
        let title = d.one_in(2);
        Exported { title, country: d.one_in(2) }
    });
    let campaign = d.one_in(6).then(|| a_name(d));
    let editing = d.one_in(5);
    let busy = d.one_in(5);
    FrameContent { title, short, icon, icon_ink, summary, country, views, time, editing, measure, measure_flag, busy, window, back, exported, expand, expand_key: None, counted: None, campaign, pane: d.one_in(10) }
}
fn a_control(d: &mut Draws) -> FrameControl {
    use FrameControl::*;
    [Grip, Icon, Title, Measure, Country, ViewMenu, Time, Back, Menu, Expand, Crumb(1), Crumb(2), Total, Scope][d.below(14) as usize]
}
fn a_layout(d: &mut Draws, content: &FrameContent, cx: &Ctx<'_>) -> frame::FrameLayout {
    let width = 60.0 + d.below(700) as f32;
    let height = 80.0 + d.below(300) as f32;
    let shows = !d.one_in(4);
    let column = d.one_in(3).then(|| 40.0 + d.below(700) as f32);
    let mut layout = if d.one_in(2) { frame::layout_spanning(content, (width, height), shows, column, cx) } else { frame::layout_in(content, (width, height), shows, column, cx) };
    if d.one_in(4) {
        layout.back_disc = layout.back.map(|r| r.translate(3.0, 40.0));
    }
    layout
}
fn scope_text(x: Option<&frame::Scope>) -> String {
    x.map_or("-".to_owned(), |x| format!("{}={}", x.phrases.len(), x.text()))
}
pub fn header_marks(d: &mut Draws, out: &mut String) {
    let looks = all_looks();
    for _ in 0..9000 {
        let cx = cx(&looks[d.below(2) as usize]);
        let content = a_frame(d);
        let layout = a_layout(d, &content, &cx);
        let hover = d.maybe(a_control);
        let (pressed, lit, reduced) = (d.one_in(3), d.one_in(2), d.one_in(3));
        let mut made = Out0::new();
        frame::marks(&content, &layout, hover, lit, reduced, &cx, &mut made);
        frame::lights(&content, &layout, Lights { hover, pressed, lit }, &cx, &mut made);
        let stop = match d.below(4) {
            0 => KeyStop::Panel,
            1 => KeyStop::Body(3),
            _ => KeyStop::Control(a_control(d)),
        };
        let place = d.maybe(a_box);
        frame::ring(&layout, stop, place, &cx, &mut made);
        let names: Vec<String> = layout.measure.iter().chain(&layout.controls).map(|x| format!("{}={}{}", x.name, p(&x.label), rect_text(x.hit))).collect();
        writeln!(out, "header {} | {} | {:?}", rect_text(layout.body), names.join(";"), layout.folded).unwrap();
        let heading = d.one_in(3).then_some("Heading");
        writeln!(out, "left {} {}", scope_text(frame::dropped(&content, &layout).as_ref()), frame::header_words(&content, &layout, heading).join("|")).unwrap();
        sheet(out, made);
    }
}

fn a_total(d: &mut Draws) -> Option<frame::Total> {
    d.maybe(|d| {
        let value = recorded(d);
        let format = form(d);
        let unit = maybe(d).map(Arc::from);
        frame::Total { value, format, unit, out: if d.one_in(4) { Some(recorded(d)) } else { None } }
    })
}
pub fn a_foot(d: &mut Draws) -> Foot {
    let scope = a_scope(d);
    let total = a_total(d);
    let all = d.one_in(3).then(|| d.below(5000) as usize);
    Foot { scope, total, all, share: d.one_in(4).then(|| "12%".to_owned()) }
}
pub fn foot_marks(d: &mut Draws, out: &mut String) {
    let looks = all_looks();
    for _ in 0..9000 {
        let cx = cx(&looks[d.below(2) as usize]);
        let title = TITLES[d.below(5) as usize];
        let path = d.one_in(3).then(|| a_drill(d));
        let share = d.one_in(3).then_some("12%");
        let scope = a_scope(d);
        let total = a_total(d);
        let all = d.one_in(3).then(|| d.below(5000) as usize);
        let hover = d.maybe(a_control);
        let body = Rect::from_size(8.0, 40.25, 20.0 + d.below(700) as f32, d.below(300) as f32);
        let counted = d.one_in(5).then(|| a_box(d));
        let content = FootContent { title, path: path.as_ref(), share, scope: scope.as_ref(), total: total.as_ref(), all };
        let mut frame_content = FrameContent { title: title.to_owned(), measure: d.maybe(a_name), ..FrameContent::default() };
        if d.one_in(3) {
            frame_content.back = Some(a_drill(d));
        }
        let layout = frame::layout_in(&frame_content, (90.0 + d.below(400) as f32, 200.0), true, None, &cx);
        let held = Arc::new(unheld::Unheld::default());
        let _entered = held.enter();
        let mut made = begun(d);
        let on_title = d.one_in(4);
        let (rest, placed) = if on_title { (body, frame::foot_on_title(&mut made, &content, &layout, &cx)) } else { frame::foot(&mut made, &content, body, counted, hover, &cx) };
        writeln!(out, "foot {} {} | {} {} {} {} {}", p(&frame::foot_height(&content, &cx)), rect_text(rest), p(&placed.band.map(|r| r.y0)), p(&placed.total.map(|r| r.x0)), p(&placed.scope.map(|r| (r.x0, r.x1))), p(&placed.title_note), p(&placed.collapsed)).unwrap();
        if let Some(total) = &total {
            let tip = frame::total_tooltip(&total.of_all(all), body);
            writeln!(out, "tip {} {}", tip.rows[0].label, tip.rows[0].value.printed().0).unwrap();
        }
        let header = [title.to_owned(), "Measure: Rows".to_owned(), a_phrase(d).words()];
        writeln!(out, "once {}", scope_text(frame::said_once(scope.clone(), &header, total.as_ref().and_then(|t| t.unit.as_deref())).as_ref())).unwrap();
        sheet(out, made);
    }
    let _ = (Theme::built_in(Mode::Dark), Block::Gone);
}

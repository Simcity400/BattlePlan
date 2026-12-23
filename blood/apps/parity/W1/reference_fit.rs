use crate::p::{Draws, p};
use crate::value::said;
use scene_marks::{Color, GlyphId, PlacedGlyph, ShapedText, TextMeasure};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens, TypeFamily, TypeRole, TypeStyle};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;
use widget_core::Paint;
use widget_core::ctx::{Ctx, FlagSet, baseline, first_word, mix, over, readable_on, unique_ends, word_ends};
use widget_core::paint::Resolve;
use widget_core::series::{SeriesColours, country_paint, faction_paint, slot_named, slot_of};
use widget_core::tooltip::{Pattern, Swatch};

/// Letters of three widths. Both sides measure like this, so that only what widgets make of it is compared.
pub struct Ruled;
fn wide(c: char, style: &TypeStyle) -> f32 {
    let share = if c.is_ascii_digit() { 0.55 } else if matches!(c, 'i' | 'l' | '.' | ' ' | ',') { 0.25 } else { 0.6 };
    let family = if style.family == TypeFamily::Tables { 1.125 } else { 1.0 };
    share * style.size * family
}
impl TextMeasure for Ruled {
    fn shape(&self, text: &str, style: &TypeStyle, max_width: Option<f32>) -> ShapedText {
        let lay = |text: &str| {
            let mut out = ShapedText { ascent: style.size * 0.75, descent: style.size * 0.25, ..ShapedText::default() };
            for c in text.chars() {
                out.glyphs.push(PlacedGlyph { id: GlyphId(c as u32), x: out.width.round() as i32, y: 0 });
                out.width += wide(c, style);
            }
            out
        };
        let whole = lay(text);
        let Some(max) = max_width.filter(|&max| whole.width > max) else { return whole };
        let mut cut = text.to_owned();
        while cut.pop().is_some() {
            let short = lay(&format!("{cut}…"));
            if short.width <= max {
                return ShapedText { truncated: true, ..short };
            }
        }
        ShapedText { truncated: true, ..lay("") }
    }
}

const ROLES: [TypeRole; 5] = [TypeRole::Body, TypeRole::Label, TypeRole::Data, TypeRole::Rank, TypeRole::Title];
const NAMES: [&str; 16] = ["1st Panzer Division", "2nd Panzer Division", "Panzer", "Infantry - Motorised", "Großdeutschland", "HMS Hood", "HMS Hood (sunk)", "12", "1,234", "Soviet Union", "Soviet Volunteers", "", "½ track", "A / B / C", "Rifles / Tanks / Aircraft", "one\ntwo words here\n\nthree"];
pub fn a_name(d: &mut Draws) -> String {
    let name = NAMES[d.below(16) as usize];
    if d.one_in(4) { format!("{name} {}", said(d)) } else { name.to_owned() }
}
fn line(x: &ShapedText) -> String {
    let text: String = x.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect();
    format!("[{text}|{}{}{}{}]", p(&x.width), p(&x.truncated), p(&x.number), p(&x.ascent))
}
fn lines(x: &[ShapedText]) -> String {
    x.iter().map(line).collect()
}
fn maybe_line(x: Option<ShapedText>) -> String {
    x.map_or("-".to_owned(), |x| line(&x))
}
pub fn looks() -> Vec<(Tokens, FamilyStyles)> {
    [(Mode::Dark, 1.0), (Mode::Light, 1.25)].map(|(mode, scale)| { let t = Tokens::resolve(Theme::built_in(mode), Scale::new(scale).unwrap()); let styles = t.styles(); (t, styles) }).into()
}
pub fn fits(d: &mut Draws, out: &mut String) {
    let looks = looks();
    for _ in 0..12000 {
        let (tokens, styles) = &looks[d.below(2) as usize];
        let mut cx = Ctx::new(tokens, styles, &Ruled, 0).naming(!d.one_in(6));
        if d.one_in(3) {
            cx = cx.in_family(TypeFamily::Tables);
        }
        let role = ROLES[d.below(5) as usize];
        let text = a_name(d);
        let room = d.below(160) as f32;
        writeln!(out, "ends {:?} {}", word_ends(&text), first_word(&text)).unwrap();
        writeln!(out, "words {} {}", maybe_line(cx.fit_words(&text, role, room)), line(&cx.fit_whole(&text, role, room))).unwrap();
        writeln!(out, "joined {} {}", line(&cx.fit_joined(&text, role, room)), maybe_line(cx.fit_entire(&text, role, room))).unwrap();
        writeln!(out, "shape {} {}", line(&cx.shape(&text, role, Some(room))), p(&baseline(3.0, 22.5, &cx.shape(&text, role, None)))).unwrap();
        let most = d.below(4) as usize;
        writeln!(out, "clamped {}", lines(&cx.wrap_clamped(&text, role, room, most))).unwrap();
        writeln!(out, "within {}", lines(&cx.wrap_within(&text, role, room, most))).unwrap();
        writeln!(out, "wrap {}", lines(&cx.wrap(&text, role, room))).unwrap();
        let names: Vec<String> = d.many(5, a_name);
        let views: Vec<&str> = names.iter().map(String::as_str).collect();
        writeln!(out, "unique {:?}", unique_ends(views.iter().copied())).unwrap();
        let rooms: Vec<f32> = names.iter().map(|_| d.below(400) as f32).collect();
        let set = cx.flag_set(views.iter().copied().zip(rooms), role);
        writeln!(out, "flags {} {} {}", set.named(), p(&cx.least_widths(&views, role)), p(&cx.least_widest(&names, role))).unwrap();
        let flag = d.one_in(2);
        let set = if d.one_in(2) { FlagSet::Named } else { FlagSet::Bare };
        writeln!(out, "beside {}", maybe_line(cx.fit_beside(&text, role, room, flag, set))).unwrap();
    }
}

fn hex(c: Color) -> String {
    format!("{:x}", c.0)
}
fn a_colour(d: &mut Draws) -> Color {
    Color(d.next() as u32)
}
fn a_paint(d: &mut Draws) -> Paint {
    match d.below(4) {
        0 => Paint::Recorded(Color(a_colour(d).0 | 0xff00_0000)),
        1 => Paint::Role(scene_style::ColourRole::ALL[d.below(97) as usize]),
        _ => Paint::Series(d.below(40) as u8),
    }
}
fn paint(x: Option<Paint>) -> String {
    match x {
        None => "-".to_owned(),
        Some(Paint::Recorded(c)) => hex(c),
        Some(Paint::Series(slot)) => format!("s{slot}"),
        Some(Paint::Role(role)) => role.name().to_owned(),
        Some(Paint::UnknownRole(_)) => "?".to_owned(),
    }
}
pub fn colours(d: &mut Draws, out: &mut String) {
    let looks = looks();
    for _ in 0..1500 {
        let (tokens, _) = &looks[d.below(2) as usize];
        let (a, b, c) = (a_colour(d), a_colour(d), a_colour(d));
        writeln!(out, "mix {} {} {}", hex(mix(a, b, d.below(101) as f32 / 100.0)), hex(over(a, b)), hex(readable_on(a, b, c))).unwrap();
        let own = a_paint(d);
        writeln!(out, "paint {} {} {}", paint(Some(own)), hex(own.resolve(tokens)), hex(Swatch::Legend(a, Pattern::Dot).resolve(tokens))).unwrap();
        let id = d.next() >> d.below(60);
        writeln!(out, "slot {} {} {}", paint(Some(slot_of(id))), paint(Some(faction_paint(id))), slot_named(&said(d))).unwrap();
        let mut known = BTreeMap::new();
        known.insert("c#1".to_owned(), [1, 2, 3]);
        known.insert("c#1@x".to_owned(), [4, 5, 6]);
        known.insert("GER".to_owned(), [7, 8, 9]);
        let key = ["c#1", "c#1@x", "c#1@y", "GER", "GER.1", "c#1.a@b", "x", ""][d.below(8) as usize];
        writeln!(out, "country {}", paint(country_paint(Some(&Arc::new(known)), key))).unwrap();
        let mut book = SeriesColours::new(tokens);
        let wanted: Vec<(u64, Paint)> = d.many(9, |d| { let key = d.below(9); (key, a_paint(d)) });
        let mut dealt = book.deal(wanted.clone());
        let follows = dealt.follow(100, &3);
        writeln!(out, "dealt {} {follows} {}", wanted.iter().map(|(k, x)| paint(dealt.paint(k, *x))).collect::<Vec<_>>().join(","), p(&dealt.get(&100).map(|x| x.map(u32::from)))).unwrap();
        let ranked: Vec<(u64, u8)> = (0..d.below(10)).map(|n| (n, d.below(16) as u8)).collect();
        writeln!(out, "ranked {} {:?} {}", book.left(), book.deal_ranked(ranked), book.left()).unwrap();
        writeln!(out, "held {} {} {}", p(&book.hold(d.below(20) as u8)), p(&book.first()), SeriesColours::room(tokens)).unwrap();
    }
}

fn an_entry(d: &mut Draws, n: usize) -> widget_core::paint::LegendEntry {
    use widget_core::Art;
    use widget_core::paint::LegendEntry;
    let label = a_name(d);
    let colour = a_colour(d);
    let hidden = d.one_in(5);
    let size = d.maybe(|d| [0.0, 1.0, 2.5, -1.0, 7.0][d.below(5) as usize]);
    let art = match d.below(5) {
        0 => Some(Art::new("flag-chain/1/x", "flag")),
        1 => Some(Art::new("icon", "icon")),
        2 => Some(Art::missing("icon", "gone")),
        _ => None,
    };
    let flag_name = d.one_in(3).then(|| "GER".to_owned());
    let dash = d.one_in(6).then_some((2.0, 3.0));
    LegendEntry { hatched: d.one_in(6), hidden, size, art, flag_name, dash, id: Some(Arc::from(format!("e{n}"))), ..LegendEntry::new(label, colour) }
}
fn swatch(x: Option<Swatch>) -> String {
    match x {
        Some(Swatch::Legend(c, pattern)) => format!("{}{}", hex(c), pattern as u8),
        Some(Swatch::Paint(own, pattern)) => format!("{}{}", paint(Some(own)), pattern as u8),
        None => "-".to_owned(),
    }
}
fn entry(x: &widget_core::paint::LegendEntry) -> String {
    let rows: Vec<String> = x.folded.iter().map(|row| format!("{}{}{}{}", row.label, swatch(row.swatch), p(&row.art.is_some()), p(&row.label_icon.is_some()))).collect();
    format!("<{} {} {} {}{}{} {} {}>", x.label, hex(x.colour), x.pattern as u8, p(&x.hidden), p(&x.clipped), p(&x.art.is_some()), x.id.as_deref().unwrap_or("-"), rows.join("|"))
}
fn rect(r: scene_marks::Rect) -> String {
    format!("{},{},{},{}", p(&r.x0), p(&r.y0), p(&r.x1), p(&r.y1))
}
pub fn legends(d: &mut Draws, out: &mut String) {
    use widget_core::legend_at::{LegendAt, split};
    use widget_core::paint::*;
    let looks = looks();
    for _ in 0..8000 {
        let (tokens, styles) = &looks[d.below(2) as usize];
        let cx = Ctx::new(tokens, styles, &Ruled, 0);
        let n = d.below(9) as usize;
        let entries: Vec<LegendEntry> = (0..n).map(|n| an_entry(d, n)).collect();
        let at = [LegendAt::Top, LegendAt::Bottom, LegendAt::Side][d.below(3) as usize];
        let width = d.below(700) as f32;
        let height = d.below(400) as f32;
        let note = d.one_in(3).then_some("in thousands");
        let body = scene_marks::Rect::new(10.0, 20.0, 10.0 + width, 20.0 + height);
        let lines = legend_lines(at, height, &cx);
        let rows = legend_rows_at(&entries, width, note, at, &cx);
        writeln!(out, "rows {} {lines} {} {}", rows.iter().map(|r| format!("{}-{}", r.start, r.end)).collect::<Vec<_>>().join(","), legend_room(lines, at, &cx), p(&legend_height(&entries, width, height, note, &cx))).unwrap();
        writeln!(out, "side {} {} {}", p(&legend_side_width(&entries, &cx)), plot_beside_legend(body, &cx), wide(body, &cx)).unwrap();
        writeln!(out, "places {}", legend_places(&entries, body, note, at, &cx).into_iter().map(rect).collect::<Vec<_>>().join(" ")).unwrap();
        let open = d.one_in(5);
        let most = d.maybe(|d| d.below(8) as usize);
        let shown = legend_fold(entries.clone(), width, Fold { lines, open }, most, note, at, &cx);
        writeln!(out, "fold {}", shown.iter().map(entry).collect::<String>()).unwrap();
        for id in ["e0", "e3", "@more"] {
            let tip = legend_tip(&shown, id, body);
            writeln!(out, "tip {}", tip.map_or("-".to_owned(), |x| format!("{} {} {}", x.title, x.click.map_or("-".to_owned(), |c| format!("{c:?}")), x.rows.len()))).unwrap();
        }
        let (band, side) = (d.below(120) as f32, if d.one_in(9) { f32::NAN } else { d.below(300) as f32 });
        let made = split(body, at, d.one_in(2), band, side, 6.0);
        writeln!(out, "split {} {} {}", rect(made.legend), rect(made.plot), made.at as u8).unwrap();
        let hidden: Vec<Arc<str>> = d.many(4, |d| Arc::from(["a", "b", "c"][d.below(3) as usize]));
        writeln!(out, "toggled {}", widget_core::legend_toggle::toggled(&hidden, "b").join(",")).unwrap();
    }
}

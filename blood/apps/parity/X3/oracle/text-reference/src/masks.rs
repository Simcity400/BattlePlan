use crate::{Digest, save};
use scene_text::{GlyphBitmap, Ink, InkedGlyph, TextSystem, raster_glyph};
use skrifa::instance::{Location, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};
use std::fmt::Write;
use vello_cpu::{Level, kurbo};

const WORKERS: usize = 4;
/// `STEM_DARKENING` of scene-text: dark ink, light ink.
const DARKENING: [f32; 2] = [0.0, 0.16];

fn level(name: &str) -> Level {
    match name {
        "fused" => {
            let best = vello_cpu::RenderSettings::default().level;
            assert!(matches!(best, Level::Avx2(_)), "this processor has no fused multiply-add");
            best
        }
        // SAFETY: every processor with AVX2, and every one the app has run on, has SSE4.2.
        "plain" => Level::Sse4_2(unsafe { fearless_simd::x86::Sse4_2::new_unchecked() }),
        _ => panic!("the level is `fused` or `plain`"),
    }
}

fn numbers(list: &str) -> Vec<u32> {
    match list.split_once("..") {
        Some((from, rest)) => {
            let (to, step) = rest.split_once('/').expect("FROM..TO/STEP");
            (from.parse().expect("a number")..=to.parse().expect("a number")).step_by(step.parse().expect("a number")).collect()
        }
        None => list.split(',').map(|n| n.parse().expect("a number")).collect(),
    }
}

fn located(font: &FontRef<'_>, weight: u32) -> Location {
    let varies = font.axes().iter().any(|a| a.tag() == Tag::new(b"wght"));
    if varies { font.axes().location([("wght", weight as f32)]) } else { Location::default() }
}

fn glyphs(font: &FontRef<'_>) -> u32 {
    use skrifa::raw::TableProvider;
    font.maxp().map_or(0, |maxp| u32::from(maxp.num_glyphs()))
}

pub fn digests(path: &str, index: &str, level_name: &str, sizes: &str, weights: &str, out: &str) {
    let data = std::fs::read(path).expect("read the font");
    let index: u32 = index.parse().expect("index");
    let level = level(level_name);
    let mut jobs: Vec<(u32, u32, usize)> = Vec::new();
    for size in numbers(sizes) {
        for weight in numbers(weights) {
            jobs.extend([(size, weight, 0), (size, weight, 1)]);
        }
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut lines: Vec<(usize, String)> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..WORKERS)
            .map(|_| {
                s.spawn(|| {
                    let font = FontRef::from_index(&data, index).expect("font");
                    let mut done = Vec::new();
                    let (mut path, mut resources) = (kurbo::BezPath::new(), vello_cpu::Resources::new());
                    loop {
                        let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(&(size, weight, ink)) = jobs.get(at) else { return done };
                        let location = located(&font, weight);
                        let mut digest = Digest::new();
                        for glyph in 0..glyphs(&font) {
                            let mask = raster_glyph(&font, &location, glyph, size as f32 / 64.0, DARKENING[ink], level, &mut path, &mut resources);
                            digest.number(mask.width);
                            digest.number(mask.height);
                            digest.number(mask.left as u32);
                            digest.number(mask.top as u32);
                            digest.bytes(&mask.data);
                        }
                        done.push((at, format!("{size} {weight} {ink} {:016x}\n", digest.0)));
                    }
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().expect("worker")).collect()
    });
    lines.sort();
    save(out, &lines.into_iter().map(|(_, line)| line).collect::<String>());
}

pub fn one(path: &str, index: &str, level_name: &str, size: &str, weight: &str, ink: &str, glyph: &str) {
    let data = std::fs::read(path).expect("read the font");
    let font = FontRef::from_index(&data, index.parse().expect("index")).expect("font");
    let location = located(&font, weight.parse().expect("weight"));
    let ink: usize = ink.parse().expect("ink");
    let size: u32 = size.parse().expect("size");
    let glyph: u32 = glyph.parse().expect("glyph");
    let mask = raster_glyph(&font, &location, glyph, size as f32 / 64.0, DARKENING[ink], level(level_name), &mut kurbo::BezPath::new(), &mut vello_cpu::Resources::new());
    println!("{} {} {} {}", mask.width, mask.height, mask.left, mask.top);
    for row in mask.data.chunks(mask.width.max(1) as usize) {
        println!("{}", row.iter().map(|a| format!("{a:3}")).collect::<Vec<_>>().join(" "));
    }
}

struct Lines(String);

impl Lines {
    fn add(&mut self, name: char, numbers: &[f32]) {
        self.0.push(' ');
        self.0.push(name);
        for n in numbers {
            write!(self.0, ",{:08x}", n.to_bits()).expect("text");
        }
    }
}

impl OutlinePen for Lines {
    fn move_to(&mut self, x: f32, y: f32) {
        self.add('M', &[x, y]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.add('L', &[x, y]);
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.add('Q', &[a, b, x, y]);
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.add('C', &[a, b, c, d, x, y]);
    }
    fn close(&mut self) {
        self.add('Z', &[]);
    }
}

/// Every glyph's outline, the coordinates as the bits of their floats, before the axis is turned.
pub fn outlines(path: &str, index: &str, size: &str, weight: &str, out: &str) {
    let data = std::fs::read(path).expect("read the font");
    let font = FontRef::from_index(&data, index.parse().expect("index")).expect("font");
    let location = located(&font, weight.parse().expect("weight"));
    let size = size.parse::<u32>().expect("size") as f32 / 64.0;
    let mut text = String::new();
    for glyph in 0..glyphs(&font) {
        let mut pen = Lines(String::new());
        match font.outline_glyphs().get(GlyphId::new(glyph)) {
            None => {}
            Some(outline) => {
                if outline.draw(DrawSettings::unhinted(Size::new(size), &location), &mut pen).is_err() {
                    pen.0.push_str(" broken");
                }
            }
        }
        writeln!(text, "{glyph}{}", pen.0).expect("text");
    }
    save(out, &text);
}

/// What scene-text keeps of a face, its axes in use, and every character it covers.
pub fn face(path: &str, index: &str, out: &str) {
    let data = std::fs::read(path).expect("read the font");
    let font = FontRef::from_index(&data, index.parse().expect("index")).expect("font");
    let m = font.metrics(Size::unscaled(), &Location::default());
    let mut text = format!("upem {} ascent {:08x} descent {:08x}\n", m.units_per_em, m.ascent.to_bits(), (-m.descent).to_bits());
    for weight in (100..=900).step_by(50) {
        let place = located(&font, weight);
        let coords: String = place.coords().iter().filter(|_| place.coords().iter().any(|c| c.to_bits() != 0)).map(|c| format!(" {}", c.to_bits())).collect();
        writeln!(text, "weight {weight}:{coords}").expect("text");
    }
    let charmap = font.charmap();
    for c in '\0'..=char::MAX {
        if let Some(glyph) = charmap.map(c) {
            writeln!(text, "{:x} {}", u32::from(c), glyph.to_u32()).expect("text");
        }
    }
    for weight in [100, 400, 555, 700] {
        let location = located(&font, weight);
        for size in [10.0f32, 13.25, 40.0] {
            let metrics = font.glyph_metrics(Size::new(size), &location);
            let mut digest = Digest::new();
            for glyph in 0..glyphs(&font) + 2 {
                digest.number(metrics.advance_width(GlyphId::new(glyph)).unwrap_or(-1.0).to_bits());
            }
            writeln!(text, "advances {weight} {size:?} {:016x}", digest.0).expect("text");
        }
    }
    save(out, &text);
}

/// A font file with some bytes changed: mostly in the list of tables and in the heads of the tables, where it hurts.
fn damaged(whole: &[u8], random: &mut crate::unicode::Random) -> Vec<u8> {
    let mut file = whole.to_vec();
    let word = |file: &[u8], at: usize| file.get(at..at + 4).map_or(0, |b| u64::from(u32::from_be_bytes(b.try_into().expect("four bytes"))));
    for _ in 0..1 + random.below(6) {
        let tables = u64::from(whole[4]) << 8 | u64::from(whole[5]);
        let table = 12 + 16 * random.below(tables.max(1)) as usize;
        let (start, len) = (word(whole, table + 8), word(whole, table + 12));
        let at = match random.below(8) {
            0 => random.below(12 + 16 * tables),
            1..=4 => start + random.below(len.clamp(1, 60)),
            _ => start + random.below(len.max(1)),
        };
        let value = match random.below(4) {
            0 => 0,
            1 => 255,
            _ => random.below(256) as u8,
        };
        if let Some(byte) = file.get_mut(at as usize) {
            *byte = value;
        }
    }
    file
}

/// What is left of a font after damage: its measures, some characters, and the advances and outlines of some glyphs.
pub fn damage(path: &str, index: &str, seed: &str, count: &str, out: &str) {
    let whole = std::fs::read(path).expect("read the font");
    let index = index.parse().expect("index");
    let mut random = crate::unicode::Random(seed.parse().expect("seed"));
    std::panic::set_hook(Box::new(|_| {}));
    let mut text = String::new();
    for _ in 0..count.parse::<u32>().expect("count") {
        let file = damaged(&whole, &mut random);
        let picks: Vec<u64> = (0..12).map(|_| random.next()).collect();
        let line = std::panic::catch_unwind(|| {
            let Ok(font) = FontRef::from_index(&file, index) else { return "refused".to_owned() };
            let mut digest = Digest::new();
            let m = font.metrics(Size::unscaled(), &Location::default());
            digest.number(u32::from(m.units_per_em));
            digest.number(m.ascent.to_bits());
            digest.number(m.descent.to_bits());
            let location = located(&font, 650);
            let map = font.charmap();
            for c in ['A', 'e', '9', '\u{e9}', '\u{416}', '\u{4e2d}', '\u{1f600}'] {
                digest.number(map.map(c).map_or(u32::MAX, skrifa::GlyphId::to_u32));
            }
            let mut line = format!("{:016x}", digest.0);
            let glyphs = u64::from(glyphs(&font));
            let metrics = font.glyph_metrics(Size::new(13.0), &location);
            for pick in &picks {
                let glyph = GlyphId::new((pick % (glyphs + 2)) as u32);
                let mut digest = Digest::new();
                digest.number(metrics.advance_width(glyph).unwrap_or(-1.0).to_bits());
                let mut pen = Lines(String::new());
                if let Some(outline) = font.outline_glyphs().get(glyph) {
                    let _ = outline.draw(DrawSettings::unhinted(Size::new(13.0), &location), &mut pen);
                }
                digest.bytes(pen.0.as_bytes());
                write!(line, " {:08x}", digest.0 as u32).expect("text");
            }
            line
        });
        writeln!(text, "{}", line.unwrap_or_else(|_| "panic".to_owned())).expect("text");
    }
    save(out, &text);
}

/// The glyph of every pair of a character and a selector that the font names, and of the pairs beside them.
pub fn pairs(path: &str, index: &str, out: &str) {
    let data = std::fs::read(path).expect("read the font");
    let font = FontRef::from_index(&data, index.parse().expect("index")).expect("font");
    let charmap = font.charmap();
    let mut text = String::new();
    for (c, selector, _) in charmap.variant_mappings() {
        for (c, selector) in [(c, selector), (c + 1, selector), (c.saturating_sub(1), selector), (c, selector + 1)] {
            let found = match charmap.map_variant(c, selector) {
                None => "none".to_owned(),
                Some(skrifa::charmap::MapVariant::UseDefault) => "usual".to_owned(),
                Some(skrifa::charmap::MapVariant::Variant(glyph)) => glyph.to_u32().to_string(),
            };
            writeln!(text, "{c:x} {selector:x} {found}").expect("text");
        }
    }
    save(out, &text);
}

/// The masks above go through `raster_glyph`. This checks that it is what the app itself calls.
pub fn same_as_the_app(sizes: &str, weights: &str) {
    use scene_marks::TextMeasure;
    let app = TextSystem::bundled_only();
    let text: String = (' '..='~').chain('\u{a1}'..='\u{17f}').chain('\u{391}'..='\u{3c9}').chain('\u{410}'..='\u{44f}').collect();
    let (mut compared, mut differ) = (0, 0);
    for size in numbers(sizes) {
        for weight in numbers(weights) {
            let style = scene_style::TypeStyle { size: size as f32 / 64.0, line_height: 0.0, weight: weight as u16, tracking: 0.0, tabular: false, family: scene_style::TypeFamily::Interface };
            for placed in app.shape(&text, &style, None).glyphs {
                let (_, bytes_long, index, glyph, size_q, weight_q) = app.glyph_of(placed.id).expect("a known glyph");
                let bytes = scene_text::bundled_fonts().iter().map(|f| f.bytes).chain(scene_text::theme_faces().iter().map(|f| f.bytes)).find(|b| b.len() == bytes_long).expect("built in");
                let font = FontRef::from_index(bytes, index).expect("font");
                for (at, ink) in [Ink::Dark, Ink::Light].into_iter().enumerate() {
                    let app_mask: GlyphBitmap = app.raster(InkedGlyph { id: placed.id, ink }.id, ink);
                    let ours = raster_glyph(&font, &located(&font, u32::from(weight_q)), glyph, size_q as f32 / 64.0, DARKENING[at], level("fused"), &mut kurbo::BezPath::new(), &mut vello_cpu::Resources::new());
                    compared += 1;
                    differ += u32::from(app_mask != ours);
                }
            }
        }
    }
    println!("{compared} masks of the app, {differ} differ");
    assert_eq!(differ, 0);
}

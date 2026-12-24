use crate::{Digest, save};
use skrifa::instance::{Location, Size};
use skrifa::outline::{DrawSettings, HintingInstance, OutlinePen, SmoothMode, Target};
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};
use std::fmt::Write;
use vello_cpu::{Level, color, kurbo};

const WORKERS: usize = 4;

fn level(name: &str) -> Level {
    match name {
        "fused" => {
            let best = vello_cpu::RenderSettings::default().level;
            assert!(matches!(best, Level::Avx2(_)), "this processor has no fused multiply-add");
            best
        }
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

fn count(font: &FontRef<'_>) -> u32 {
    use skrifa::raw::TableProvider;
    font.maxp().map_or(0, |maxp| u32::from(maxp.num_glyphs()))
}

struct Pen {
    path: kurbo::BezPath,
    by: f64,
    said: Digest,
    lines: Option<String>,
}

impl Pen {
    fn note(&mut self, name: u8, numbers: &[f32]) {
        self.said.bytes(&[name]);
        for n in numbers {
            self.said.number(n.to_bits());
        }
        if let Some(lines) = &mut self.lines {
            lines.push(' ');
            lines.push(name as char);
            for n in numbers {
                write!(lines, ",{n}").expect("text");
            }
        }
    }
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.note(b'M', &[x, y]);
        self.path.move_to((x as f64 + self.by, -y as f64));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.note(b'L', &[x, y]);
        self.path.line_to((x as f64 + self.by, -y as f64));
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.note(b'Q', &[a, b, x, y]);
        self.path.quad_to((a as f64 + self.by, -b as f64), (x as f64 + self.by, -y as f64));
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.note(b'C', &[a, b, c, d, x, y]);
        self.path.curve_to((a as f64 + self.by, -b as f64), (c as f64 + self.by, -d as f64), (x as f64 + self.by, -y as f64));
    }
    fn close(&mut self) {
        self.note(b'Z', &[]);
        self.path.close_path();
    }
}

struct Face<'a> {
    glyphs: skrifa::outline::OutlineGlyphCollection<'a>,
    hinting: Option<HintingInstance>,
    level: Level,
}

impl<'a> Face<'a> {
    fn open(font: &FontRef<'a>, level: Level) -> Self {
        let glyphs = font.outline_glyphs();
        let hinting = HintingInstance::new(&glyphs, Size::unscaled(), skrifa::instance::LocationRef::default(), Target::default()).ok();
        Self { glyphs, hinting, level }
    }

    fn draw(&mut self, glyph: u32, size: f32, location: &Location, pen: &mut Pen) -> Option<()> {
        let target = Target::Smooth { mode: SmoothMode::Normal, symmetric_rendering: true, preserve_linear_metrics: true };
        let outline = self.glyphs.get(GlyphId::new(glyph))?;
        let location: skrifa::instance::LocationRef<'_> = location.into();
        let size = Size::new(size);
        match &mut self.hinting {
            Some(hinting) => {
                if hinting.size() != size || hinting.location().coords() != location.coords() || hinting.target() != target {
                    hinting.reconfigure(&self.glyphs, size, location, target).ok()?;
                }
                outline.draw(DrawSettings::hinted(hinting, false), pen).ok()?;
            }
            None => {
                outline.draw(DrawSettings::unhinted(size, location), pen).ok()?;
            }
        }
        Some(())
    }

    fn mask(&mut self, glyph: u32, size: f32, location: &Location, bin: u32, wordy: bool) -> (Digest, String) {
        let mut pen = Pen { path: kurbo::BezPath::new(), by: f64::from(bin) * 0.25, said: Digest::new(), lines: wordy.then(String::new) };
        let mut digest = Digest::new();
        if self.draw(glyph, size, location, &mut pen).is_none() {
            pen = Pen { path: kurbo::BezPath::new(), by: 0.0, said: Digest::new(), lines: wordy.then(String::new) };
        }
        digest.bytes(&pen.said.0.to_le_bytes());
        let bounds = pen.path.control_box().expand();
        let (width, height) = (bounds.width() as u16, bounds.height() as u16);
        for n in [bounds.x0 as i32 as u32, bounds.y0 as i32 as u32, u32::from(width), u32::from(height)] {
            digest.number(n);
        }
        let mut text = format!("{} {} {width} {height}{}", bounds.x0 as i32, bounds.y0 as i32, pen.lines.unwrap_or_default());
        if width > 0 && height > 0 {
            let mut ctx = vello_cpu::RenderContext::new_with(width, height, vello_cpu::RenderSettings { level: self.level, ..Default::default() });
            ctx.set_transform(kurbo::Affine::translate((-bounds.x0, -bounds.y0)));
            ctx.set_paint(color::OpaqueColor::<color::Srgb>::WHITE);
            ctx.fill_path(&pen.path);
            let mut dest = vello_cpu::Pixmap::new(width, height);
            ctx.render(&mut dest, &mut vello_cpu::Resources::new());
            let alpha: Vec<u8> = dest.data_as_u8_slice().chunks(4).map(|p| p[3]).collect();
            digest.bytes(&alpha);
            if wordy {
                let mut own = Digest::new();
                own.bytes(&alpha);
                write!(text, " {:016x}", own.0).expect("text");
            }
        }
        (digest, text)
    }
}

pub fn digests(path: &str, index: u32, level_name: &str, sizes: &str, weights: &str, out: &str) {
    let data = std::fs::read(path).expect("read the font");
    let level = level(level_name);
    let mut jobs: Vec<(u32, u32)> = Vec::new();
    for size in numbers(sizes) {
        jobs.extend(numbers(weights).into_iter().map(|weight| (size, weight)));
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut lines: Vec<(usize, String)> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..WORKERS)
            .map(|_| {
                s.spawn(|| {
                    let font = FontRef::from_index(&data, index).expect("font");
                    let mut face = Face::open(&font, level);
                    let mut done = Vec::new();
                    loop {
                        let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(&(size, weight)) = jobs.get(at) else { return done };
                        let location = located(&font, weight);
                        let mut digest = Digest::new();
                        for glyph in 0..count(&font) {
                            let (one, _) = face.mask(glyph, size as f32 / 64.0, &location, glyph % 4, false);
                            digest.bytes(&one.0.to_le_bytes());
                        }
                        done.push((at, format!("{size} {weight} {:016x}\n", digest.0)));
                    }
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().expect("worker")).collect()
    });
    lines.sort();
    save(out, &lines.into_iter().map(|(_, line)| line).collect::<String>());
}

pub fn glyphs(path: &str, index: u32, level_name: &str, size: u32, weight: u32, bin: u32, out: &str) {
    let data = std::fs::read(path).expect("read the font");
    let font = FontRef::from_index(&data, index).expect("font");
    let mut face = Face::open(&font, level(level_name));
    let location = located(&font, weight);
    let mut text = String::new();
    for glyph in 0..count(&font) {
        let (digest, words) = face.mask(glyph, size as f32 / 64.0, &location, if bin > 3 { glyph % 4 } else { bin }, true);
        writeln!(text, "{glyph} {:016x} {words}", digest.0).expect("text");
    }
    save(out, &text);
}

pub fn fonts(list: &str, level_name: &str, sizes: &str, weights: &str, out: &str) {
    let level = level(level_name);
    let list = std::fs::read_to_string(list).expect("read the list");
    let files: Vec<(u32, &str)> = list.lines().filter_map(|l| l.split_once(' ')).map(|(index, path)| (index.parse().expect("a number"), path)).collect();
    std::panic::set_hook(Box::new(|_| {}));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut lines: Vec<(usize, String)> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..WORKERS)
            .map(|_| {
                s.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(&(index, path)) = files.get(at) else { return done };
                        let data = std::fs::read(path).expect("read the font");
                        let name = path.rsplit('/').next().unwrap_or(path);
                        let mut text = String::new();
                        for size in numbers(sizes) {
                            for weight in numbers(weights) {
                                let said = std::panic::catch_unwind(|| match FontRef::from_index(&data, index) {
                                    Ok(font) => {
                                        let mut face = Face::open(&font, level);
                                        let location = located(&font, weight);
                                        let mut digest = Digest::new();
                                        for glyph in 0..count(&font) {
                                            let (one, _) = face.mask(glyph, size as f32 / 64.0, &location, glyph % 4, false);
                                            digest.bytes(&one.0.to_le_bytes());
                                        }
                                        format!("{} {:016x}", count(&font), digest.0)
                                    }
                                    Err(_) => "no font".to_owned(),
                                });
                                writeln!(text, "{name} {index} {size} {weight} {}", said.unwrap_or_else(|_| "panic".to_owned())).expect("text");
                            }
                        }
                        done.push((at, text));
                    }
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().expect("worker")).collect()
    });
    lines.sort();
    save(out, &lines.into_iter().map(|(_, line)| line).collect::<String>());
}

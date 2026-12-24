use crate::record::{Record, Scene, everywhere, select};
use egui::epaint::FontColorTransferFunction;
use egui::epaint::text::{CharIndex, Fonts, TextOptions, cursor::CCursor};
use egui::epaint::{Brush, CircleShape, ClippedShape, PathShape, PathStroke, RectShape, StrokeKind, TextShape, TextureId};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align, Color32, CornerRadius, FontFamily, FontId, Mesh, Pos2, Rect, Shape, Stroke, pos2, vec2};
use std::sync::Arc;

pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    fn one<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len() as u64) as usize]
    }
    fn share(&mut self) -> f32 {
        self.below(1 << 20) as f32 / (1 << 20) as f32
    }
    fn length(&mut self) -> f32 {
        match self.below(5) {
            0 => self.below(12) as f32,
            1 => self.below(40) as f32 / 8.0,
            2 => self.share() * 3.0,
            3 => self.share() * 60.0,
            _ => self.share() * 400.0,
        }
    }
    fn at(&mut self) -> Pos2 {
        let one = |r: &mut Self| match r.below(3) {
            0 => r.below(600) as f32,
            1 => r.below(2400) as f32 / 4.0,
            _ => r.share() * 620.0 - 10.0,
        };
        pos2(one(self), one(self))
    }
    fn colour(&mut self) -> Color32 {
        match self.below(6) {
            0 => Color32::TRANSPARENT,
            1 => Color32::WHITE,
            2 => Color32::from_rgb(self.below(256) as u8, self.below(256) as u8, self.below(256) as u8),
            _ => Color32::from_rgba_unmultiplied(self.below(256) as u8, self.below(256) as u8, self.below(256) as u8, self.below(256) as u8),
        }
    }
    fn stroke(&mut self) -> Stroke {
        match self.below(4) {
            0 => Stroke::NONE,
            1 => Stroke::new(1.0, self.colour()),
            2 => Stroke::new(self.below(20) as f32 / 4.0, self.colour()),
            _ => Stroke::new(self.share() * 6.0, self.colour()),
        }
    }
    fn kind(&mut self) -> StrokeKind {
        self.one(&[StrokeKind::Inside, StrokeKind::Middle, StrokeKind::Outside])
    }
}

fn shape(r: &mut Random) -> Shape {
    match r.below(9) {
        0..=2 => {
            let min = r.at();
            let rect = Rect::from_min_size(min, vec2(r.length(), r.length()));
            let whole = |r: &mut Random| r.one(&[0, 0, 1, 2, 3, 4, 6, 8, 12, 17, 18, 40, 90, 255]);
            let same = whole(r);
            let corner = if r.below(2) == 0 { CornerRadius::same(same) } else { CornerRadius { nw: whole(r), ne: whole(r), sw: whole(r), se: whole(r) } };
            let mut shape = RectShape::new(rect, corner, r.colour(), r.stroke(), r.kind());
            if r.below(4) == 0 {
                shape.blur_width = r.one(&[1.0, 4.0, 8.0, 24.0, 60.0, 0.4]);
            }
            if r.below(6) == 0 {
                shape.brush = Some(Arc::new(Brush { fill_texture_id: TextureId::User(3), uv: Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, r.share())) }));
            }
            Shape::Rect(shape)
        }
        3..=4 => Shape::Circle(CircleShape { center: r.at(), radius: r.length() / 2.0, fill: r.colour(), stroke: r.stroke() }),
        5 => {
            let from = r.at();
            let to = match r.below(3) {
                0 => pos2(from.x, r.at().y),
                1 => pos2(r.at().x, from.y),
                _ => r.at(),
            };
            Shape::LineSegment { points: [from, to], stroke: r.stroke() }
        }
        6..=7 => {
            let count = r.one(&[1, 2, 2, 3, 4, 5, 9, 33, 40]);
            let around = r.at();
            let reach = r.length().max(1.0);
            let convex = r.below(2) == 0;
            let mut points: Vec<Pos2> = (0..count)
                .map(|at| if convex { around + egui::Vec2::angled(at as f32 / count as f32 * std::f32::consts::TAU) * reach } else { around + vec2(r.share() * reach, r.share() * reach) })
                .collect();
            if r.below(6) == 0 && count > 2 {
                points[1] = points[0];
            }
            let closed = r.below(2) == 0;
            let stroke = r.stroke();
            let stroke = PathStroke::new(stroke.width, stroke.color);
            Shape::Path(PathShape { points, closed, fill: if closed { r.colour() } else { Color32::TRANSPARENT }, stroke })
        }
        _ => {
            let mut mesh = Mesh::with_texture(TextureId::User(r.below(2)));
            mesh.add_rect_with_uv(Rect::from_min_size(r.at(), vec2(r.length(), r.length())), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), r.colour());
            Shape::Mesh(Arc::new(mesh))
        }
    }
}

fn format(r: &mut Random, families: &[&str]) -> TextFormat {
    let family = match r.one(families) {
        "proportional" => FontFamily::Proportional,
        "monospace" => FontFamily::Monospace,
        name => FontFamily::Name(name.into()),
    };
    let size = match r.below(3) {
        0 => r.one(&[11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 20.0, 28.0]),
        1 => 8.0 + r.below(160) as f32 / 8.0,
        _ => 6.0 + r.share() * 40.0,
    };
    let mut format = TextFormat { font_id: FontId::new(size, family), color: if r.below(5) == 0 { Color32::PLACEHOLDER } else { r.colour() }, ..Default::default() };
    if r.below(3) > 0 {
        format.coords = egui::epaint::text::VariationCoords::new([(b"wght", r.one(&[400.0, 500.0, 550.0, 600.0, 700.0, 333.0]))]);
    }
    if r.below(2) == 0 {
        format.extra_letter_spacing = r.one(&[0.1, -0.1, 0.24, 1.0, -0.4]);
    }
    if r.below(5) == 0 {
        format.line_height = Some(size * (0.8 + r.share()));
    }
    if r.below(8) == 0 {
        format.valign = r.one(&[Align::Min, Align::Center, Align::Max]);
    }
    format
}

const PIECES: &[&str] = &[
    "the ", "campaign ", "AV", "To", "fi", "ffl", " ", "  ", "\n", "\n\n", "\t", "-", "…", ",", ".", "1,234", "0.0%", "Ä", "é", "e\u{301}", "ß", "Жуков ", "Ελλάδα ", "Việt ", "東京", "日本語の文章。", "漢字かな交じり", "한국어 ", "العربية ", "שלום ", "ไทย", "हिन्दी ", "👍", "👨\u{200d}👩\u{200d}👧", "🇪🇸", "♦", "→", "•", "“quoted” ",
    "\u{a0}", "\u{2009}", "\u{202f}", "\u{200b}", "\u{200d}", "\u{feff}", "\r\n", "https://example.com/a/b?c=d&e", "C:/games/recordings/", "x\u{20dd}", "\u{25fb}", "\u{fffd}", "\u{e000}", "\u{534d}", "\u{5350}", "\u{e0ff}", "\u{effd}", "\u{f0ff}", "\u{f200}", "\u{10ffff}", "½", "№", "a\u{308}\u{323}", "ff", "rn", "Il1|",
];

fn job(r: &mut Random, families: &[&str], words: &[String]) -> LayoutJob {
    let mut job = LayoutJob::default();
    for _ in 0..1 + r.below(3) * r.below(2) {
        let mut text = String::new();
        for _ in 0..r.below(14) {
            if !words.is_empty() && r.below(3) == 0 {
                text.push_str(&words[r.below(words.len() as u64) as usize]);
                text.push(' ');
            } else {
                text.push_str(r.one(PIECES));
            }
        }
        let leading = if r.below(6) == 0 { r.share() * 30.0 } else { 0.0 };
        let format = format(r, families);
        job.append(&text, leading, format);
    }
    job.wrap = match r.below(3) {
        0 => TextWrapping::default(),
        1 => TextWrapping::wrap_at_width(r.length()),
        _ => TextWrapping::truncate_at_width(r.length()),
    };
    if r.below(5) == 0 {
        job.halign = r.one(&[Align::Center, Align::Max]);
    }
    job.break_on_newline = r.below(8) != 0;
    if r.below(8) == 0 {
        job.first_row_min_height = r.length();
    }
    job
}

fn fonts(kind: u64) -> (&'static str, egui::FontDefinitions, &'static [&'static str]) {
    let own = |name: &str| Some(name.to_owned());
    match kind {
        5 => ("map", egui::FontDefinitions::default(), &["proportional", "monospace"]),
        0 => ("recorder", recorder_app::kit::fonts(), &["proportional", "monospace"]),
        1 => {
            let families: scene_text::Families = [own("Manrope"), own("IBM Plex Sans Condensed"), None, own("IBM Plex Mono"), own("Space Mono")];
            ("app|Manrope|IBM_Plex_Sans_Condensed|-|IBM_Plex_Mono|Space_Mono", app_base::style::fonts_for(&families, Some(&scene_text::Catalogue::bundled_shared())), &["proportional", "monospace", "display", "tables", "diagnostics", "figures"])
        }
        2 => {
            let families: scene_text::Families = [own("Space Grotesk"), own("Fraunces"), own("Space Grotesk"), None, own("Fraunces")];
            ("app|Space_Grotesk|Fraunces|Space_Grotesk|-|Fraunces", app_base::style::fonts_for(&families, Some(&scene_text::Catalogue::bundled_shared())), &["proportional", "monospace", "display", "tables", "diagnostics", "figures"])
        }
        _ => ("app", app_base::style::fonts(), &["proportional", "proportional", "monospace", "display", "figures"]),
    }
}

fn options(max_texture_side: usize, dark: bool) -> TextOptions {
    let color_transfer_function = if dark { FontColorTransferFunction::DARK_MODE_DEFAULT } else { FontColorTransferFunction::LIGHT_MODE_DEFAULT };
    TextOptions { max_texture_side, color_transfer_function, ..Default::default() }
}

pub fn all(to: &mut Record, seed: u32, count: u32) {
    for number in 0..count {
        let mut r = Random((u64::from(seed) << 32) | u64::from(number));
        let (name, definitions, families) = fonts(r.below(6));
        let (scale, _) = r.one(&crate::surfaces::SCALES);
        let side = r.one(&[2048, 2048, 16384, 1024]);
        let scale = if r.below(6) == 0 { 0.6 + r.share() * 2.4 } else { scale };
        let options = options(side, r.below(2) == 0);
        let selection = egui::style::Selection { bg_fill: r.colour(), stroke: Stroke::new(1.0, r.colour()) };
        let mut laid = Fonts::new(options, definitions.clone());
        let mut shapes = Vec::new();
        for _ in 0..12 {
            let clip_rect = match r.below(4) {
                0 => Rect::from_min_size(r.at(), vec2(r.length(), r.length())),
                _ => everywhere(),
            };
            let shape = if r.below(3) == 0 {
                let mut galley = laid.with_pixels_per_point(scale).layout_job(job(&mut r, families, &[]));
                if r.below(4) == 0 {
                    let count = galley.rows.iter().map(|row| row.char_count_including_newline().0 as u64).sum::<u64>();
                    let mut cursor = || CCursor { index: CharIndex(r.below(count + 1) as usize), prefer_next_row: r.below(2) == 0 };
                    let (from, to) = (cursor(), cursor());
                    galley = select(&galley, &selection, from, to);
                }
                let mut text = TextShape::new(r.at(), galley, Color32::from_rgb(1, 2, 3));
                if r.below(4) == 0 {
                    text.opacity_factor = r.share() * 1.2;
                }
                if r.below(6) == 0 {
                    text.underline = r.stroke();
                }
                Shape::Text(text)
            } else {
                shape(&mut r)
            };
            shapes.push(ClippedShape { clip_rect, shape });
        }
        to.scene(&Scene { name: &format!("made up {seed} {number}"), fonts: name, definitions: &definitions, scale, options, selection, dithering: true }, shapes);
    }
}

fn fonts_with(file: &str, index: u32) -> egui::FontDefinitions {
    let mut definitions = app_base::style::fonts();
    let data = egui::FontData { index, ..egui::FontData::from_owned(std::fs::read(file).expect("read the font")) };
    definitions.font_data.insert("chosen".to_owned(), Arc::new(data));
    for list in definitions.families.values_mut() {
        list.insert(0, "chosen".to_owned());
    }
    definitions
}

fn fonts_before(file: &str, index: u32) -> egui::FontDefinitions {
    let mut definitions = app_base::style::fonts();
    let bytes: &'static [u8] = Vec::leak(std::fs::read(file).expect("read the font"));
    chrome_controls::text::last_resort_fonts(&mut definitions, [("last", bytes, index)]);
    definitions
}

pub fn texts(to: &mut Record, list: &str, seed: u32, font: Option<(&str, u32)>, last: bool) {
    let words: Vec<String> = std::fs::read_to_string(list).expect("read the texts").lines().map(str::to_owned).collect();
    let mut r = Random(u64::from(seed) << 40);
    for (number, some) in words.chunks(40).enumerate() {
        let (name, definitions, families) = match font {
            Some(("installed", _)) => {
                assert!(!scene_text::cjk_faces().is_empty(), "this computer has no Chinese font");
                ("installed".to_owned(), app_base::style::fonts(), &["proportional", "monospace", "figures"][..])
            }
            Some((file, index)) if last => (format!("last|{index}|{file}"), fonts_before(file, index), &["proportional", "monospace", "figures"][..]),
            Some((file, index)) => (format!("file|{index}|{file}"), fonts_with(file, index), &["proportional", "monospace", "figures"][..]),
            None => {
                let (name, definitions, families) = fonts(r.below(6));
                (name.to_owned(), definitions, families)
            }
        };
        let (scale, _) = r.one(&crate::surfaces::SCALES);
        let side = if number % 2 == 0 { 2048 } else { 1024 };
        let options = options(side, number % 3 != 0);
        let mut laid = Fonts::new(options, definitions.clone());
        let shapes = some
            .iter()
            .map(|text| {
                let format = format(&mut r, families);
                let wrap = if r.below(2) == 0 { f32::INFINITY } else { 60.0 + r.length() };
                let mut job = LayoutJob::single_section(text.clone(), format);
                job.wrap.max_width = wrap;
                let galley = laid.with_pixels_per_point(scale).layout_job(job);
                ClippedShape { clip_rect: everywhere(), shape: Shape::Text(TextShape::new(r.at(), galley, Color32::from_rgb(9, 8, 7))) }
            })
            .collect();
        to.scene(&Scene { name: &format!("texts {seed} {number}"), fonts: &name, definitions: &definitions, scale, options, selection: egui::Visuals::dark().selection, dithering: true }, shapes);
    }
}

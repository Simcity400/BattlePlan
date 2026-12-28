use egui::epaint::text::{Fonts, TextOptions, cursor::CCursor};
use egui::epaint::{ClippedPrimitive, ClippedShape, ColorMode, FontColorTransferFunction, Primitive, StrokeKind, TextureId, WHITE_UV};
use egui::{Align, Color32, FontDefinitions, FontFamily, Galley, Pos2, Rect, Shape, Stroke, text::LayoutJob};
use std::fmt::Write;
use std::sync::Arc;

#[derive(Default)]
pub struct Record {
    shapes: String,
    answers: String,
    pictures: String,
    card: Option<crate::card::Card>,
}

pub struct Scene<'a> {
    pub name: &'a str,
    pub fonts: &'a str,
    pub definitions: &'a FontDefinitions,
    pub scale: f32,
    pub options: TextOptions,
    pub selection: egui::style::Selection,
    pub dithering: bool,
}

fn bits(out: &mut String, numbers: &[f32]) {
    for n in numbers {
        write!(out, " {:08x}", n.to_bits()).expect("text");
    }
}

fn colour(out: &mut String, c: Color32) {
    let [r, g, b, a] = c.to_array();
    write!(out, " {r:02x}{g:02x}{b:02x}{a:02x}").expect("text");
}

fn stroke(out: &mut String, s: Stroke) {
    bits(out, &[s.width]);
    colour(out, s.color);
}

fn kind(k: StrokeKind) -> &'static str {
    match k {
        StrokeKind::Inside => " in",
        StrokeKind::Middle => " mid",
        StrokeKind::Outside => " out",
    }
}

fn rect(out: &mut String, r: Rect) {
    bits(out, &[r.min.x, r.min.y, r.max.x, r.max.y]);
}

fn texture(id: TextureId) -> u64 {
    match id {
        TextureId::Managed(n) => n,
        TextureId::User(n) => 1_000_000 + n,
    }
}

pub fn family(f: &FontFamily) -> String {
    match f {
        FontFamily::Proportional => "proportional".to_owned(),
        FontFamily::Monospace => "monospace".to_owned(),
        FontFamily::Name(name) => name.to_string(),
    }
}

fn hex(out: &mut String, text: &str) {
    out.push_str(" =");
    for b in text.bytes() {
        write!(out, "{b:02x}").expect("text");
    }
}

fn align(a: Align) -> &'static str {
    match a {
        Align::Min => " min",
        Align::Center => " mid",
        Align::Max => " max",
    }
}

fn job(out: &mut String, job: &LayoutJob) {
    let w = &job.wrap;
    let cut = w.max_rows == 1;
    assert!((cut || w.max_rows == usize::MAX) && w.break_anywhere == cut && w.overflow_character == Some('…'), "a way to wrap the app was thought never to use");
    assert!(!job.justify && job.round_output_to_gui && (job.halign == Align::Min || !job.keep_trailing_whitespace), "a layout the app was thought never to use");
    bits(out, &[w.max_width, job.first_row_min_height]);
    write!(out, " {} {} {}", u8::from(cut), u8::from(job.break_on_newline), align(job.halign).trim()).expect("text");
    hex(out, &job.text);
    write!(out, " {}", job.sections.len()).expect("text");
    for s in &job.sections {
        let f = &s.format;
        bits(out, &[s.leading_space]);
        write!(out, " {} {} {}", s.byte_range.start.0, s.byte_range.end.0, family(&f.font_id.family).replace(' ', "_")).expect("text");
        bits(out, &[f.font_id.size, f.extra_letter_spacing]);
        match f.line_height {
            Some(h) => bits(out, &[h]),
            None => out.push_str(" -"),
        }
        colour(out, f.color);
        assert!(f.background == Color32::TRANSPARENT && !f.italics && f.underline == Stroke::NONE && f.strikethrough == Stroke::NONE, "a letter the app was thought never to draw");
        let coords: &[(egui::epaint::text::Tag, f32)] = f.coords.as_ref();
        assert!(coords.iter().all(|(tag, _)| *tag == egui::epaint::text::Tag::new(b"wght")), "an axis the app was thought never to use");
        match coords.last() {
            None => out.push_str(" -"),
            Some((_, value)) => bits(out, &[*value]),
        }
        out.push_str(align(f.valign));
    }
}

fn flat(shapes: Vec<ClippedShape>) -> Vec<ClippedShape> {
    let mut out = Vec::new();
    for ClippedShape { clip_rect, shape } in shapes {
        match shape {
            Shape::Vec(inner) => out.extend(flat(inner.into_iter().map(|shape| ClippedShape { clip_rect, shape }).collect())),
            shape => out.push(ClippedShape { clip_rect, shape }),
        }
    }
    out
}

pub fn select(laid: &Arc<Galley>, selection: &egui::style::Selection, from: CCursor, to: CCursor) -> Arc<Galley> {
    let mut chosen = Arc::clone(laid);
    let visuals = egui::Visuals { selection: *selection, ..egui::Visuals::dark() };
    egui::text_selection::visuals::paint_text_selection(&mut chosen, &visuals, &egui::text::CCursorRange::two(from, to), None);
    chosen
}

fn selected_in(laid: &Arc<Galley>, drawn: &Galley, selection: &egui::style::Selection) -> Option<(CCursor, CCursor, Arc<Galley>)> {
    let count: usize = laid.rows.iter().map(|row| row.char_count_including_newline().0).sum();
    let cursor = |index, prefer_next_row| CCursor { index: egui::epaint::text::CharIndex(index), prefer_next_row };
    for way in 0..4 {
        let way = (way + count) % 4;
        for from in 0..count {
            for to in from + 1..=count {
                let (from, to) = (cursor(from, way & 1 != 0), cursor(to, way & 2 != 0));
                let chosen = select(laid, selection, from, to);
                if same_but_places(&chosen, drawn) {
                    return Some((from, to, chosen));
                }
            }
        }
    }
    None
}

fn same_but_places(a: &Galley, b: &Galley) -> bool {
    a.rect == b.rect
        && a.rows.len() == b.rows.len()
        && a.rows.iter().zip(&b.rows).all(|(a, b)| {
            let (m, n) = (&a.visuals.mesh, &b.visuals.mesh);
            a.pos == b.pos && a.size == b.size && m.indices == n.indices && m.vertices.len() == n.vertices.len() && m.vertices.iter().zip(&n.vertices).all(|(v, w)| v.pos == w.pos && v.color == w.color)
        })
}

impl Record {
    pub fn new(card: Option<crate::card::Card>) -> Self {
        Self { card, ..Default::default() }
    }

    pub fn save(self, shapes: &str, answers: &str) {
        crate::save(shapes, &self.shapes);
        crate::save(answers, if self.card.is_some() { &self.pictures } else { &self.answers });
    }

    fn galley(&mut self, g: &Galley) {
        let out = &mut self.answers;
        out.push_str("text");
        rect(out, g.rect);
        rect(out, g.mesh_bounds);
        let size = g.intrinsic_size();
        bits(out, &[size.x, size.y]);
        writeln!(out, " {} {}", u8::from(g.elided), g.rows.len()).expect("text");
        for row in &g.rows {
            out.push_str("row");
            bits(out, &[row.pos.x, row.pos.y, row.size.x, row.size.y]);
            write!(out, " {}", u8::from(row.ends_with_newline)).expect("text");
            for glyph in &row.glyphs {
                write!(out, " {:x}", u32::from(glyph.chr)).expect("text");
                bits(out, &[glyph.pos.x, glyph.pos.y, glyph.advance_width]);
            }
            out.push('\n');
        }
        let count: usize = g.rows.iter().map(|row| row.char_count_including_newline().0).sum();
        out.push_str("cursors");
        for index in 0..=count.min(40) {
            for prefer_next_row in [false, true] {
                let at = g.pos_from_cursor(CCursor { index: egui::epaint::text::CharIndex(index), prefer_next_row });
                bits(out, &[at.min.x, at.min.y, at.max.y]);
            }
        }
        out.push_str("\npointed");
        let area = g.rect.expand(9.0);
        for i in 0..12u8 {
            let share = f32::from(i) / 11.0;
            let height = |y: f32| area.min.y + area.height().min(4000.0) * y;
            for y in [height(0.0), height(0.3), height(0.55), height(1.0), g.rect.min.y - 3.0, g.rect.max.y + 3.0] {
                let at = egui::vec2(area.min.x + area.width().min(4000.0) * share, y);
                let cursor = g.cursor_from_pos(at);
                write!(out, " {}{}", cursor.index.0, if cursor.prefer_next_row { "+" } else { "" }).expect("text");
            }
        }
        out.push('\n');
    }

    pub fn scene(&mut self, scene: &Scene<'_>, shapes: Vec<ClippedShape>) {
        let mut fonts = Fonts::new(scene.options, scene.definitions.clone());
        let usual = TextOptions { max_texture_side: scene.options.max_texture_side, color_transfer_function: scene.options.color_transfer_function, ..Default::default() };
        assert!(scene.options == usual, "{}: letters fitted in another way", scene.name);
        let ground = match scene.options.color_transfer_function {
            FontColorTransferFunction::Off => "light",
            FontColorTransferFunction::TwoCoverageMinusCoverageSq => "dark",
            FontColorTransferFunction::Gamma(_) => panic!("{}: a transfer the app was thought never to use", scene.name),
        };
        let dithering = u8::from(scene.dithering);
        write!(self.shapes, "scene {} {} {} {ground} {dithering}", scene.name.replace(' ', "_"), scene.fonts, scene.options.max_texture_side).expect("text");
        bits(&mut self.shapes, &[scene.scale]);
        self.shapes.push('\n');
        writeln!(self.answers, "scene {}", scene.name.replace(' ', "_")).expect("text");
        let mut again = Vec::new();
        for ClippedShape { clip_rect, shape } in flat(shapes) {
            let mut line = String::new();
            let shape = match shape {
                Shape::Noop => continue,
                Shape::Vec(_) | Shape::Ellipse(_) | Shape::QuadraticBezier(_) | Shape::CubicBezier(_) | Shape::Callback(_) => panic!("{}: a shape the app was thought never to draw", scene.name),
                Shape::Circle(c) => {
                    line.push_str("circle");
                    bits(&mut line, &[c.center.x, c.center.y, c.radius]);
                    colour(&mut line, c.fill);
                    stroke(&mut line, c.stroke);
                    Shape::Circle(c)
                }
                Shape::LineSegment { points, stroke: s } => {
                    line.push_str("line");
                    bits(&mut line, &[points[0].x, points[0].y, points[1].x, points[1].y]);
                    stroke(&mut line, s);
                    Shape::LineSegment { points, stroke: s }
                }
                Shape::Path(p) => {
                    let ColorMode::Solid(ink) = p.stroke.color else { panic!("a stroke with a colour of its own for each place") };
                    write!(line, "path {}", u8::from(p.closed)).expect("text");
                    colour(&mut line, p.fill);
                    stroke(&mut line, Stroke::new(p.stroke.width, ink));
                    assert!(p.stroke.kind == StrokeKind::Middle, "{}: a path with its line beside it", scene.name);
                    write!(line, " {}", p.points.len()).expect("text");
                    for at in &p.points {
                        bits(&mut line, &[at.x, at.y]);
                    }
                    Shape::Path(p)
                }
                Shape::Rect(r) => {
                    line.push_str("rect");
                    rect(&mut line, r.rect);
                    let c = r.corner_radius;
                    write!(line, " {} {} {} {}", c.nw, c.ne, c.sw, c.se).expect("text");
                    colour(&mut line, r.fill);
                    stroke(&mut line, r.stroke);
                    line.push_str(kind(r.stroke_kind));
                    assert!(r.round_to_pixels.is_none(), "{}: a rect that says how it is rounded", scene.name);
                    bits(&mut line, &[r.blur_width]);
                    assert!(r.angle == 0.0, "{}: a turned rect", scene.name);
                    match &r.brush {
                        None => line.push_str(" -"),
                        Some(brush) => {
                            write!(line, " {}", texture(brush.fill_texture_id)).expect("text");
                            rect(&mut line, brush.uv);
                        }
                    }
                    Shape::Rect(r)
                }
                Shape::Mesh(m) => {
                    assert!(m.texture_id != TextureId::default() || m.vertices.iter().all(|v| v.uv == WHITE_UV), "{}: triangles that show letters", scene.name);
                    write!(line, "mesh {} {} {}", texture(m.texture_id), m.vertices.len(), m.indices.len()).expect("text");
                    for v in &m.vertices {
                        bits(&mut line, &[v.pos.x, v.pos.y, v.uv.x, v.uv.y]);
                        colour(&mut line, v.color);
                    }
                    for i in &m.indices {
                        write!(line, " {i}").expect("text");
                    }
                    Shape::Mesh(m)
                }
                Shape::Text(mut t) => {
                    assert!(t.angle == 0.0, "{}: a turned text", scene.name);
                    let laid = fonts.with_pixels_per_point(scene.scale).layout_job((*t.galley.job).clone());
                    line.push_str("text");
                    bits(&mut line, &[t.pos.x, t.pos.y, t.opacity_factor]);
                    colour(&mut line, t.fallback_color);
                    assert!(t.override_text_color.is_none(), "{}: a text in another colour", scene.name);
                    stroke(&mut line, t.underline);
                    job(&mut line, &laid.job);
                    self.galley(&laid);
                    let mut laid = laid;
                    if !same_but_places(&laid, &t.galley) {
                        let found = selected_in(&laid, &t.galley, &scene.selection);
                        let (from, to, chosen) = found.unwrap_or_else(|| panic!("{}: a text that was changed after it was laid out: {:?}", scene.name, laid.job.text));
                        laid = chosen;
                        write!(line, " selected {} {} {} {}", from.index.0, u8::from(from.prefer_next_row), to.index.0, u8::from(to.prefer_next_row)).expect("text");
                        colour(&mut line, scene.selection.bg_fill);
                        colour(&mut line, scene.selection.stroke.color);
                    }
                    t.galley = laid;
                    Shape::Text(t)
                }
            };
            self.shapes.push_str("in");
            rect(&mut self.shapes, clip_rect);
            self.shapes.push(' ');
            self.shapes.push_str(&line);
            self.shapes.push('\n');
            again.push(ClippedShape { clip_rect, shape });
        }
        let atlas = fonts.texture_atlas();
        let primitives = egui::epaint::Tessellator::new(scene.scale, Default::default(), atlas.size(), atlas.prepared_discs()).tessellate_shapes(again);
        if let Some(card) = &mut self.card {
            let digest = card.digest(&primitives, atlas.image(), scene.scale, scene.dithering);
            writeln!(self.pictures, "scene {}\npicture {digest:016x}", scene.name.replace(' ', "_")).expect("text");
        }
        for ClippedPrimitive { clip_rect, primitive } in &primitives {
            let Primitive::Mesh(mesh) = primitive else { continue };
            write!(self.answers, "mesh {} {} {}", texture(mesh.texture_id), mesh.vertices.len(), mesh.indices.len()).expect("text");
            rect(&mut self.answers, *clip_rect);
            self.answers.push('\n');
            for v in &mesh.vertices {
                self.answers.push('v');
                bits(&mut self.answers, &[v.pos.x, v.pos.y, v.uv.x, v.uv.y]);
                colour(&mut self.answers, v.color);
                self.answers.push('\n');
            }
            let mut digest = crate::Digest::new();
            for i in &mesh.indices {
                digest.number(*i);
            }
            writeln!(self.answers, "order {:016x}", digest.0).expect("text");
        }
        let mut digest = crate::Digest::new();
        for pixel in &atlas.image().pixels {
            digest.bytes(&pixel.to_array());
        }
        writeln!(self.answers, "atlas {} {} {:016x}", atlas.size()[0], atlas.size()[1], digest.0).expect("text");
        self.shapes.push_str("end\n");
    }
}

pub fn everywhere() -> Rect {
    Rect::from_min_max(Pos2::new(-1.0e6, -1.0e6), Pos2::new(1.0e6, 1.0e6))
}

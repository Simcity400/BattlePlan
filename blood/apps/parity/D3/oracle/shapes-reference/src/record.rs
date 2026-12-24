use egui::epaint::{ClippedPrimitive, ClippedShape, ColorMode, Primitive, StrokeKind, TextureId, text::cursor::CCursor};
use egui::{Align, Color32, FontDefinitions, FontFamily, Galley, Pos2, Rect, Shape, Stroke, text::LayoutJob};
use std::fmt::Write;
use std::sync::Arc;

#[derive(Default)]
pub struct Record {
    shapes: String,
    answers: String,
}

pub struct Selected {
    pub from: usize,
    pub to: usize,
    pub fill: Color32,
    pub ink: Color32,
}

pub struct Scene<'a> {
    pub name: &'a str,
    pub fonts: &'a str,
    pub definitions: &'a FontDefinitions,
    pub scale: f32,
    pub side: usize,
    pub selected: Option<Selected>,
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
    bits(out, &[w.max_width, job.first_row_min_height]);
    let rows = if w.max_rows == usize::MAX { "-".to_owned() } else { w.max_rows.to_string() };
    write!(out, " {rows} {} {}", u8::from(w.break_anywhere), w.overflow_character.map_or("-".to_owned(), |c| format!("{:x}", u32::from(c)))).expect("text");
    write!(out, " {} {}", u8::from(job.break_on_newline), align(job.halign).trim()).expect("text");
    write!(out, " {} {} {}", u8::from(job.justify), u8::from(job.round_output_to_gui), u8::from(job.keep_trailing_whitespace)).expect("text");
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
        colour(out, f.background);
        bits(out, &[f.expand_bg]);
        let coords: &[(egui::epaint::text::Tag, f32)] = f.coords.as_ref();
        write!(out, " {}", coords.len()).expect("text");
        for (tag, value) in coords {
            write!(out, " {tag}").expect("text");
            bits(out, &[*value]);
        }
        write!(out, " {}", u8::from(f.italics)).expect("text");
        stroke(out, f.underline);
        stroke(out, f.strikethrough);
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

fn same_but_places(a: &Galley, b: &Galley) -> bool {
    a.rect == b.rect
        && a.rows.len() == b.rows.len()
        && a.rows.iter().zip(&b.rows).all(|(a, b)| {
            let (m, n) = (&a.visuals.mesh, &b.visuals.mesh);
            a.pos == b.pos && a.size == b.size && m.indices == n.indices && m.vertices.len() == n.vertices.len() && m.vertices.iter().zip(&n.vertices).all(|(v, w)| v.pos == w.pos && v.color == w.color)
        })
}

fn recoloured(from: &Galley, to: &Galley) -> Option<Vec<(Color32, Color32)>> {
    let mut map: Vec<(Color32, Color32)> = Vec::new();
    if from.rows.len() != to.rows.len() {
        return None;
    }
    for (a, b) in from.rows.iter().zip(&to.rows) {
        let (m, n) = (&a.visuals.mesh, &b.visuals.mesh);
        if m.vertices.len() != n.vertices.len() || m.indices != n.indices {
            return None;
        }
        for (v, w) in m.vertices.iter().zip(&n.vertices) {
            if v.pos != w.pos {
                return None;
            }
            match map.iter().find(|(from, _)| *from == v.color) {
                Some((_, to)) if *to != w.color => return None,
                Some(_) => {}
                None => map.push((v.color, w.color)),
            }
        }
    }
    map.retain(|(from, to)| from != to);
    Some(map)
}

fn recolour(galley: &mut Galley, map: &[(Color32, Color32)]) {
    for placed in &mut galley.rows {
        for vertex in &mut Arc::make_mut(&mut placed.row).visuals.mesh.vertices {
            if let Some((_, to)) = map.iter().find(|(from, _)| *from == vertex.color) {
                vertex.color = *to;
            }
        }
    }
}

impl Record {
    pub fn save(self, shapes: &str, answers: &str) {
        crate::save(shapes, &self.shapes);
        crate::save(answers, &self.answers);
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
            for y in [0.0_f32, 0.3, 0.55, 1.0] {
                let at = egui::vec2(area.min.x + area.width().min(4000.0) * share, area.min.y + area.height().min(4000.0) * y);
                let cursor = g.cursor_from_pos(at);
                write!(out, " {}{}", cursor.index.0, if cursor.prefer_next_row { "+" } else { "" }).expect("text");
            }
        }
        out.push('\n');
    }

    pub fn scene(&mut self, scene: &Scene<'_>, shapes: Vec<ClippedShape>) {
        let options = egui::epaint::text::TextOptions { max_texture_side: scene.side, ..Default::default() };
        let mut fonts = egui::epaint::text::Fonts::new(options, scene.definitions.clone());
        write!(self.shapes, "scene {} {} {}", scene.name.replace(' ', "_"), scene.fonts, scene.side).expect("text");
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
                    line.push_str(kind(p.stroke.kind));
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
                    line.push_str(match r.round_to_pixels {
                        None => " -",
                        Some(false) => " 0",
                        Some(true) => " 1",
                    });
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
                    match t.override_text_color {
                        Some(c) => colour(&mut line, c),
                        None => line.push_str(" -"),
                    }
                    stroke(&mut line, t.underline);
                    job(&mut line, &laid.job);
                    self.galley(&laid);
                    let mut laid = laid;
                    if !same_but_places(&laid, &t.galley) {
                        if let Some(map) = recoloured(&laid, &t.galley) {
                            write!(line, " recolour {}", map.len()).expect("text");
                            for (from, to) in &map {
                                colour(&mut line, *from);
                                colour(&mut line, *to);
                            }
                            recolour(Arc::make_mut(&mut laid), &map);
                        } else {
                            let s = scene.selected.as_ref().unwrap_or_else(|| panic!("{}: a text that was changed after it was laid out: {:?}", scene.name, laid.job.text));
                            let mut visuals = egui::Visuals::dark();
                            visuals.selection.bg_fill = s.fill;
                            visuals.selection.stroke.color = s.ink;
                            let range = egui::text::CCursorRange::two(CCursor::new(s.from), CCursor::new(s.to));
                            egui::text_selection::visuals::paint_text_selection(&mut laid, &visuals, &range, None);
                            write!(line, " selected {} {}", s.from, s.to).expect("text");
                            colour(&mut line, s.fill);
                            colour(&mut line, s.ink);
                        }
                        assert!(same_but_places(&laid, &t.galley), "{}: {:?} is not what was drawn", scene.name, laid.job.text);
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

use crate::unicode::unhex;
use crate::{Digest, save};
use scene_marks::TextMeasure;
use scene_style::{TypeFamily, TypeStyle};
use scene_text::{Catalogue, TextSystem};
use std::fmt::Write;

fn bits(text: &str) -> f32 {
    f32::from_bits(u32::from_str_radix(text, 16).expect("the bits of a float"))
}

/// `styles` holds lines `choose NAME|NAME|..` and `style SIZE WEIGHT TRACKING TABULAR FAMILY`, `cases` lines
/// `CHOICE STYLE WIDTH TEXT`. Floats are bits in hex, texts UTF-8 in hex.
const REGULAR: [&str; 10] = ["Fraunces", "IBM Plex Mono", "Manrope", "Space Mono", "Source Serif 4", "Arial", "Consolas", "DejaVu Sans", "Segoe UI", "No Such Font"];

pub fn lay(kind: &str, styles: &str, cases: &str, out: &str, whole: bool) {
    let text = match kind {
        "bundled" => TextSystem::bundled_only(),
        "system" => TextSystem::new(),
        _ => panic!("the kind is `bundled` or `system`"),
    };
    let (mut choices, mut looks) = (Vec::new(), Vec::new());
    for line in std::fs::read_to_string(styles).expect("read the styles").lines() {
        if let Some(names) = line.strip_prefix("choose ") {
            let mut families: scene_text::Families = Default::default();
            for (family, name) in families.iter_mut().zip(names.split('|')) {
                *family = (!name.is_empty()).then(|| name.to_owned());
            }
            choices.push(families);
        } else if let Some(style) = line.strip_prefix("style ") {
            let words: Vec<&str> = style.split(' ').collect();
            looks.push(TypeStyle {
                size: bits(words[0]),
                line_height: 0.0,
                weight: words[1].parse().expect("weight"),
                tracking: bits(words[2]),
                tabular: words[3] == "1",
                family: TypeFamily::ALL[words[4].parse::<usize>().expect("family")],
            });
        }
    }
    let mut answer = String::new();
    let mut chosen = usize::MAX;
    for line in std::fs::read_to_string(cases).expect("read the cases").lines() {
        let words: Vec<&str> = line.split(' ').collect();
        let choice: usize = words[0].parse().expect("choice");
        if choice != chosen {
            text.choose(choices[choice].clone());
            chosen = choice;
        }
        let style = &looks[words[1].parse::<usize>().expect("style")];
        let width = (words[2] != "-").then(|| bits(words[2]));
        let case = unhex(words[3]);
        let shaped = text.shape(&case, style, width);
        let mut digest = Digest::new();
        let mut parts = String::new();
        for placed in &shaped.glyphs {
            let (name, long, index, glyph, size, weight) = text.glyph_of(placed.id).expect("a known glyph");
            let missing = text.missing_glyph(placed.id).expect("a known glyph");
            let part = format!(" {name}:{long}:{index}:{glyph}:{size}:{weight}@{},{}[{},{},{},{}]", placed.x, placed.y, missing.0, missing.1, missing.2, missing.3);
            digest.bytes(part.as_bytes());
            if whole {
                parts.push_str(&part);
            }
        }
        writeln!(
            answer,
            "{:08x} {:08x} {:08x} {} {:08x} {} {:016x}{parts}",
            shaped.width.to_bits(),
            shaped.ascent.to_bits(),
            shaped.descent.to_bits(),
            u8::from(shaped.truncated),
            text.width(&case, style).to_bits(),
            shaped.glyphs.len(),
            digest.0
        )
        .expect("text");
    }
    save(out, &answer);
}

pub fn fonts(kind: &str, out: &str) {
    let catalogue = match kind {
        "bundled" => Catalogue::bundled_shared(),
        "system" => Catalogue::system(),
        _ => panic!("the kind is `bundled` or `system`"),
    };
    let mut answer = String::new();
    let show = |face: Option<(String, u32, String)>| face.map_or("none".to_owned(), |(place, index, name)| format!("{place}|{index}|{name}"));
    for family in catalogue.families() {
        writeln!(answer, "family {} {}", family.monospace, family.name).expect("text");
        for weight in [1, 100, 200, 300, 350, 400, 450, 500, 550, 600, 700, 800, 900, 1000] {
            writeln!(answer, " {weight} {}", show(catalogue.picked(&family.name, weight))).expect("text");
        }
    }
    for face in catalogue.stand_ins() {
        writeln!(answer, "stand-in {}", show(Some(face))).expect("text");
    }
    save(out, &answer);
}

/// The faces that together cover Chinese, Japanese and Korean, the families to choose from, the face at 400 of some, and the ink
/// for many colours.
pub fn faces(out: &str) {
    let mut answer = String::new();
    let catalogue = Catalogue::system();
    for family in catalogue.families() {
        writeln!(answer, "family {} {}", family.name, family.monospace).expect("text");
    }
    for name in REGULAR {
        match catalogue.regular(name) {
            Some((bytes, index)) => writeln!(answer, "regular {name} {index} {}", bytes.len()),
            None => writeln!(answer, "regular {name} none"),
        }
        .expect("text");
    }
    let mut digest = Digest::new();
    for color in (0..1 << 24).step_by(7) {
        digest.bytes(&[u8::from(scene_text::Ink::of_tint(color | 0xff00_0000) == scene_text::Ink::Light)]);
    }
    writeln!(answer, "inks {:016x}", digest.0).expect("text");
    for face in scene_text::cjk_faces() {
        writeln!(answer, "cjk {} {} {}", face.name, face.index, (*face.data).as_ref().len()).expect("text");
    }
    save(out, &answer);
}

/// What the shaper itself says of a text in font units, to find out where the two sides part.
pub fn raw(font: &str, weight: &str, text: &str) {
    let bytes = std::fs::read(font).expect("a font file");
    let font = harfrust::FontRef::new(&bytes).expect("a font");
    let data = harfrust::ShaperData::new(&font);
    let weight = harfrust::Variation { tag: harfrust::Tag::new(b"wght"), value: weight.parse().expect("a weight") };
    let instance = harfrust::ShaperInstance::from_variations(&font, [weight]);
    println!("coords {:?}", instance.coords().iter().map(|c| c.to_bits()).collect::<Vec<_>>());
    let shaper = data.shaper(&font).instance(Some(&instance)).build();
    let mut buffer = harfrust::UnicodeBuffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    let out = shaper.shape(buffer, harfrust::ShapeOptions::new());
    for (info, pos) in out.glyph_infos().iter().zip(out.glyph_positions()) {
        print!("{}:{}@{},{} ", info.glyph_id, pos.x_advance, pos.x_offset, pos.y_offset);
    }
    println!();
}

/// Every face of the font files that `list` names, one path a line, as fontdb reads them.
pub fn listed(list: &str, out: &str) {
    let mut db = fontdb::Database::new();
    for path in std::fs::read_to_string(list).expect("read the list").lines() {
        let _ = db.load_font_file(path);
    }
    let mut answer = String::new();
    for face in db.faces() {
        let names: Vec<String> = face.families.iter().map(|(name, _)| name.bytes().map(|b| format!("{b:02x}")).collect()).collect();
        let place = match &face.source {
            fontdb::Source::File(path) => path.to_string_lossy().into_owned(),
            _ => "elsewhere".to_owned(),
        };
        writeln!(answer, "{place}|{}|{}|{}|{}|{}|{}", face.index, face.style as u8, face.weight.0, face.stretch.to_number(), face.monospaced, names.join(",")).expect("text");
    }
    save(out, &answer);
}

/// Runs the steps of a file on an atlas: `take SIZE WEIGHT INK TEXT` lays a text and takes its glyphs, `ahead ..` draws them
/// first, `back N` gives the glyphs of the N-th text back, `again` lets the waiting ones try. After each step stands what
/// changed.
pub fn atlas(page: &str, budget: &str, steps: &str, out: &str) {
    let text = std::sync::Arc::new(TextSystem::bundled_only());
    let mut atlas = scene_text::GlyphAtlas::new(page.parse().expect("page"), budget.parse().expect("budget"), std::sync::Arc::clone(&text));
    let mut taken: Vec<Vec<scene_text::InkedGlyph>> = Vec::new();
    let mut answer = String::new();
    for line in std::fs::read_to_string(steps).expect("read the steps").lines() {
        let words: Vec<&str> = line.split(' ').collect();
        match words[0] {
            "again" => atlas.retry(),
            "back" => {
                for &one in &taken[words[1].parse::<usize>().expect("a text")] {
                    atlas.release(one);
                }
            }
            _ => {
                let style = TypeStyle {
                    size: bits(words[1]),
                    line_height: 0.0,
                    weight: words[2].parse().expect("weight"),
                    tracking: 0.0,
                    tabular: false,
                    family: TypeFamily::Interface,
                };
                let ink = if words[3] == "1" { scene_text::Ink::Light } else { scene_text::Ink::Dark };
                let glyphs: Vec<_> = text.shape(&unhex(words[4]), &style, None).glyphs.iter().map(|placed| scene_text::InkedGlyph { id: placed.id, ink }).collect();
                if words[0] == "ahead" {
                    let drawn = atlas.prerender(&glyphs);
                    atlas.acquire_batch_with(&glyphs, &drawn);
                } else {
                    atlas.acquire_batch(&glyphs);
                }
                taken.push(glyphs);
            }
        }
        let mut digest = Digest::new();
        let (uploads, table) = (atlas.take_uploads(), atlas.take_table());
        for up in &uploads {
            for n in [u32::from(up.page), up.x, up.y, up.w, up.h] {
                digest.number(n);
            }
            digest.bytes(&up.data);
        }
        for (one, e) in &table {
            let (face, glyph, size, weight) = text.key_of(one.id).expect("a known glyph");
            for n in [u32::from(face), glyph, size, u32::from(weight), u32::from(one.ink == scene_text::Ink::Light)] {
                digest.number(n);
            }
            for n in [e.page, e.x, e.y, e.w, e.h, e.left as u16, e.top as u16, u16::from(e.missing)] {
                digest.number(u32::from(n));
            }
        }
        let s = atlas.stats();
        writeln!(
            answer,
            "{} {} {:016x} {} {} {} {} {} {} {}",
            uploads.len(),
            table.len(),
            digest.0,
            s.pages,
            s.max_pages,
            s.page_bytes,
            s.resident,
            s.referenced,
            s.evictions,
            s.refused
        )
        .expect("text");
    }
    save(out, &answer);
}

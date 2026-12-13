use std::borrow::Cow;

use scene_style::TypeStyle;

use crate::Color;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, PartialOrd, Ord)]
pub struct GlyphId(pub u32);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PlacedGlyph {
    pub id: GlyphId,
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct ShapedText {
    pub glyphs: Vec<PlacedGlyph>,
    pub number: bool,
    pub width: f32,
    pub ascent: f32,
    pub descent: f32,
    pub truncated: bool,
    pub pills: Vec<Pill>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pill {
    pub first: u32,
    pub end: u32,
    pub lead: f32,
    pub width: f32,
    pub radius: f32,
    pub ink: Color,
    pub plate: Color,
}

pub trait TextMeasure {
    fn shape(&self, text: &str, style: &TypeStyle, max_width: Option<f32>) -> ShapedText;

    fn width(&self, text: &str, style: &TypeStyle) -> f32 {
        self.shape(text, style, None).width
    }
}

pub const NOT_RECORDED: &str = "Not Recorded";

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Unrecorded {
    Name,
    Adjective,
    Value,
    Text,
}

impl Unrecorded {
    pub const ALL: [Self; 4] = [Self::Name, Self::Adjective, Self::Value, Self::Text];

    pub const fn token(self) -> &'static str {
        match self {
            Self::Name => "\u{2039}name\u{203a}",
            Self::Adjective => "\u{2039}adjective\u{203a}",
            Self::Value => "\u{2039}value\u{203a}",
            Self::Text => "\u{2039}text\u{203a}",
        }
    }

    pub const fn word(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Adjective => "Adjective",
            Self::Value => "Value",
            Self::Text => "Text",
        }
    }

    pub const fn spoken(self) -> &'static str {
        match self {
            Self::Name => "name not recorded",
            Self::Adjective => "adjective not recorded",
            Self::Value => "value not recorded",
            Self::Text => "text not recorded",
        }
    }

    pub const fn reason(self) -> &'static str {
        match self {
            Self::Name => "This recording does not hold the name the game shows here",
            Self::Adjective => "This recording does not hold the adjective the game shows here",
            Self::Value => "This recording does not hold the value the game shows here",
            Self::Text => "This recording does not hold the text the game shows here",
        }
    }

    pub fn starting(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| text.starts_with(kind.token()))
    }

    pub fn starting_chars(text: &[char]) -> Option<(Self, usize)> {
        Self::ALL.into_iter().find_map(|kind| {
            let length = kind.token().chars().count();
            (text.len() >= length && text[..length].iter().copied().eq(kind.token().chars())).then_some((kind, length))
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part<'a> {
    Text(&'a str),
    Unrecorded(Unrecorded),
}

pub fn parts(text: &str) -> Vec<Part<'_>> {
    let mut out = Vec::new();
    let mut rest = text;
    let mut plain = 0;
    while let Some(at) = rest[plain..].find('\u{2039}').map(|at| plain + at) {
        match Unrecorded::starting(&rest[at..]) {
            Some(kind) => {
                if at > 0 {
                    out.push(Part::Text(&rest[..at]));
                }
                out.push(Part::Unrecorded(kind));
                rest = &rest[at + kind.token().len()..];
                plain = 0;
            }
            None => plain = at + '\u{2039}'.len_utf8(),
        }
    }
    if !rest.is_empty() {
        out.push(Part::Text(rest));
    }
    out
}

pub fn holds_unrecorded(text: &str) -> bool {
    text.contains('\u{2039}') && parts(text).iter().any(|part| matches!(part, Part::Unrecorded(_)))
}

pub fn cuts(text: &str) -> Vec<usize> {
    let mut ends = Vec::with_capacity(text.len());
    let mut at = 0;
    for part in parts(text) {
        match part {
            Part::Text(plain) => {
                ends.extend(plain.char_indices().map(|(i, _)| at + i));
                at += plain.len();
            }
            Part::Unrecorded(kind) => {
                ends.push(at);
                at += kind.token().len();
            }
        }
    }
    ends
}

pub fn spoken(text: &str) -> Cow<'_, str> {
    if !holds_unrecorded(text) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 16);
    for part in parts(text) {
        match part {
            Part::Text(plain) => out.push_str(plain),
            Part::Unrecorded(kind) => out.push_str(kind.spoken()),
        }
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::{Part, Unrecorded, parts, spoken};
    use crate::record::kind;
    use crate::{Color, GlyphId, Key, Node, Pill, PlacedGlyph, Point, Rect, Role, SceneBuilder, ShapedText};

    #[test]
    fn a_text_reads_its_unrecorded_parts_and_says_them_in_words() {
        assert_eq!(parts("Elect \u{2039}text\u{203a}"), [Part::Text("Elect "), Part::Unrecorded(Unrecorded::Text)]);
        assert_eq!(parts("\u{2039}adjective\u{203a}\u{2039}value\u{203a}"), [Part::Unrecorded(Unrecorded::Adjective), Part::Unrecorded(Unrecorded::Value)]);
        assert_eq!(parts("Vessin \u{2039}motto\u{203a} Day"), [Part::Text("Vessin \u{2039}motto\u{203a} Day")], "an angle-quoted word of no known kind is the game's own text");
        for kind in Unrecorded::ALL {
            assert_eq!(parts(kind.token()), [Part::Unrecorded(kind)]);
        }
        assert_eq!(spoken("Eliminate \u{2039}name\u{203a} Guerrillas"), "Eliminate name not recorded Guerrillas");
        assert!(matches!(spoken("Eliminate Guerrillas"), std::borrow::Cow::Borrowed(_)), "a whole text is spoken as it is");
        let text = "Elect \u{2039}text\u{203a}!";
        assert_eq!(super::cuts(text), [0, 1, 2, 3, 4, 5, 6, 6 + Unrecorded::Text.token().len()], "a text is cut before or after a part, never inside it");
    }

    #[test]
    fn a_pill_draws_its_plate_under_its_glyphs_in_its_own_ink_and_a_node_says_it_in_words() {
        let (ink, plate, white) = (Color::hex(0x606060), Color::hex(0x202020), Color::hex(0xffffff));
        let text = ShapedText {
            glyphs: (0..4).map(|i| PlacedGlyph { id: GlyphId(65 + i), x: i as i32 * 10, y: 0 }).collect(),
            width: 46.0,
            ascent: 8.0,
            descent: 2.0,
            pills: vec![Pill { first: 2, end: 4, lead: -3.0, width: 26.0, radius: 4.0, ink, plate }],
            ..ShapedText::default()
        };
        let mut b = SceneBuilder::new();
        b.text(Key::of("title"), Point::new(100.0, 50.0), &text, white);
        let said = "Elect \u{2039}text\u{203a}";
        b.node(Node::new(Key::of("title node"), Role::Cell, Rect::new(0.0, 0.0, 10.0, 10.0)).name(said).value(said, said));
        let build = b.finish();
        let records = &build.records;
        assert_eq!(records[0].kind, kind::RECT, "the plate is drawn first, under the glyphs");
        assert_eq!(records[0].a, [117.0, 42.0, 143.0, 52.0], "it spans the pill's glyphs and padding over the line's height");
        assert_eq!((records[0].color, records[0].b[0]), (plate.0, 4.0));
        let inks: Vec<u32> = records[1..].iter().map(|r| r.color).collect();
        assert_eq!(inks, [white.0, white.0, ink.0, ink.0], "the pill's glyphs take the quiet ink and the rest keep the text's");
        let node = &build.nodes[0].node;
        assert_eq!(node.name, "Elect text not recorded", "a reader hears the part named as not recorded");
        let value = node.value.as_ref().expect("a value");
        assert_eq!((value.printed.as_str(), value.spoken.as_str()), (said, "Elect text not recorded"));
    }
}

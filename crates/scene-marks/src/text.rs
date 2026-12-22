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
    pub digits: Option<std::sync::Arc<[GlyphId; 10]>>,
    pub width: f32,
    pub ascent: f32,
    pub descent: f32,
    pub truncated: bool,
    pub pills: Vec<Pill>,
}

impl ShapedText {
    pub fn enable_counter(&mut self, text: &str, face: &dyn TextMeasure, style: &TypeStyle) {
        let unsigned = text.trim().trim_start_matches(['+', '-', '−']);
        let value = unsigned.trim_end_matches(['%', 'K', 'M', 'B', 'T']);
        if !value.bytes().all(|c| c.is_ascii_digit() || matches!(c, b'.' | b','))
            || value.matches('.').count() > 1
            || self.glyphs.len() != text.chars().count()
        {
            return;
        }
        let digits = face.shape("0123456789", style, None);
        let Ok(glyphs) = <[PlacedGlyph; 10]>::try_from(digits.glyphs) else { return };
        let ids = glyphs.map(|glyph| glyph.id);
        if text.chars().zip(&self.glyphs).all(|(c, g)| !c.is_ascii_digit() || ids[c as usize - '0' as usize] == g.id) {
            self.digits = Some(std::sync::Arc::new(ids));
        }
    }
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

    fn widest<'t>(&self, texts: &mut dyn Iterator<Item = &'t str>, style: &TypeStyle) -> f32 {
        texts.map(|text| self.width(text, style)).fold(0.0, f32::max)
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
            Self::Name => "name",
            Self::Adjective => "adjective",
            Self::Value => "value",
            Self::Text => "text",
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
    !text.is_ascii() && text.contains('\u{2039}') && parts(text).iter().any(|part| matches!(part, Part::Unrecorded(_)))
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

use scene_style::TypeStyle;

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
    pub width: f32,
    pub ascent: f32,
    pub descent: f32,
    pub truncated: bool,
}

pub trait TextMeasure: Sync {
    fn shape(&self, text: &str, style: &TypeStyle, max_width: Option<f32>) -> ShapedText;

    fn width(&self, text: &str, style: &TypeStyle) -> f32 {
        self.shape(text, style, None).width
    }
}

use scene_marks::{GlyphId, PlacedGlyph, ShapedText, TextMeasure};
use scene_style::TypeStyle;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonoMeasure {
    pub em: f32,
}

impl TextMeasure for MonoMeasure {
    fn shape(&self, text: &str, style: &TypeStyle, max_width: Option<f32>) -> ShapedText {
        let advance = style.size * self.em;
        let mut glyphs = Vec::new();
        let mut width = 0.0;
        let mut truncated = false;
        for c in text.chars() {
            if max_width.is_some_and(|m| width + advance > m) {
                truncated = true;
                break;
            }
            glyphs.push(PlacedGlyph { id: GlyphId(u32::from(c)), x: width.round() as i32, y: 0 });
            width += advance;
        }
        ShapedText { glyphs, width, ascent: style.size * self.em, descent: style.size * self.em * self.em, truncated }
    }
}

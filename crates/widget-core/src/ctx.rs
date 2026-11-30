use scene_marks::{Color, ShapedText, TextMeasure};

use crate::art::{ArtAtlas, NoArt};
use scene_style::{ColourRole, FamilyStyles, RadiusRole, SpaceRole, StrokeRole, Tokens, TypeRole, TypeStyle};

#[derive(Clone, Copy)]
pub struct Ctx<'a> {
    pub tokens: &'a Tokens,
    pub styles: &'a FamilyStyles,
    pub text: &'a dyn TextMeasure,
    pub art: &'a dyn ArtAtlas,
    pub revision: u64,
}

impl<'a> Ctx<'a> {
    pub fn new(tokens: &'a Tokens, styles: &'a FamilyStyles, text: &'a dyn TextMeasure, revision: u64) -> Self {
        Self { tokens, styles, text, art: &NoArt, revision }
    }

    pub fn with_art(self, art: &'a dyn ArtAtlas) -> Self {
        Self { art, ..self }
    }

    pub fn ink(&self, role: ColourRole) -> Color {
        self.tokens.colour(role).into()
    }

    pub fn ty(&self, role: TypeRole) -> TypeStyle {
        self.tokens.type_scale.get(role)
    }

    pub fn shape(&self, text: &str, role: TypeRole, max_width: Option<f32>) -> ShapedText {
        self.text.shape(text, &self.ty(role), max_width)
    }

    pub fn space(&self, role: SpaceRole) -> f32 {
        self.tokens.space.get(role)
    }

    pub fn radius(&self, role: RadiusRole) -> f32 {
        self.tokens.radius.get(role)
    }

    pub fn stroke(&self, role: StrokeRole) -> f32 {
        self.tokens.stroke.get(role)
    }

    pub fn hairline(&self) -> f32 {
        self.stroke(StrokeRole::Hairline)
    }

    pub fn wrap(&self, text: &str, role: TypeRole, max_width: f32) -> Vec<ShapedText> {
        let style = self.ty(role);
        let mut lines = Vec::new();
        let mut line = String::new();
        for word in text.split_whitespace() {
            let candidate = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
            if !line.is_empty() && self.text.width(&candidate, &style) > max_width {
                lines.push(self.text.shape(&line, &style, Some(max_width)));
                line = word.to_owned();
            } else {
                line = candidate;
            }
        }
        if !line.is_empty() {
            lines.push(self.text.shape(&line, &style, Some(max_width)));
        }
        lines
    }
}

pub fn baseline(top: f32, height: f32, text: &ShapedText) -> f32 {
    (f32::midpoint(top, top + height) + f32::midpoint(text.ascent, -text.descent)).round()
}

pub fn shifted(mut text: ShapedText, dx: f32) -> ShapedText {
    let d = dx.round() as i32;
    for g in &mut text.glyphs {
        g.x += d;
    }
    text
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let ch = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color::rgba(ch(a.r(), b.r()), ch(a.g(), b.g()), ch(a.b(), b.b()), ch(a.a(), b.a()))
}

pub fn readable_on(fill: Color, light: Color, dark: Color) -> Color {
    let srgb = |c: Color| scene_style::Srgb8 { r: c.r(), g: c.g(), b: c.b() };
    let f = srgb(fill);
    if scene_style::contrast_ratio(srgb(light), f) >= scene_style::contrast_ratio(srgb(dark), f) { light } else { dark }
}

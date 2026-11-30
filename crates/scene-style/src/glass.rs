use crate::colour::Colour;
use crate::generated::{BACKDROP_LIGHTS, SHADOW_LAYERS};
use crate::scale::Scale;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Blend {
    Srgb,
    Linear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GlassTier {
    Full,
    Flat,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowLayer {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub colour: Colour,
}

impl ShadowLayer {
    pub(crate) fn new(x: f32, y: f32, blur: f32, spread: f32, colour: Colour, scale: Scale) -> Self {
        Self { x: scale.px(x), y: scale.px(y), blur: scale.px(blur), spread: scale.px(spread), colour }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassRecipe {
    pub tier: GlassTier,
    pub tint: Colour,
    pub blur: f32,
    pub saturation: f32,
    pub blend: Blend,
    pub highlight: Colour,
    pub edge: Colour,
    pub edge_width: f32,
    pub radius: f32,
    pub shadow: [ShadowLayer; SHADOW_LAYERS],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Backdrop {
    pub canvas: Colour,
    pub lights: [Colour; BACKDROP_LIGHTS.len()],
    pub bake_blur: f32,
    pub blend: Blend,
}

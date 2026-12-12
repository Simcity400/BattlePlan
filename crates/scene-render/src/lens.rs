use crate::gpu::LensGpu;
use scene_marks::Color;
use scene_style::{Colour, Ellipse, LensFaceRole, LiquidGlass};

fn color(c: Colour) -> Color {
    c.into()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct LensFill {
    pub inner: Color,
    pub outer: Color,
    pub shape: Ellipse,
    pub stops: [f32; 2],
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Specular {
    pub lit: Color,
    pub shade: Color,
    pub offset: f32,
    pub spread: f32,
    pub blur: f32,
    pub ring: Color,
    pub ring_width: f32,
    pub glow: Color,
    pub glow_blur: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sheen {
    pub color: Color,
    pub shape: Ellipse,
    pub reach: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Bend {
    pub bevel: f32,
    pub bevel_min: f32,
    pub strength: f32,
    pub strength_min: f32,
    pub strength_max: f32,
}

impl Bend {
    pub const NONE: Bend = Bend { bevel: 0.0, bevel_min: 0.0, strength: 0.0, strength_min: 0.0, strength_max: 0.0 };
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Lens {
    pub fill: LensFill,
    pub specular: Specular,
    pub sheen: Sheen,
    pub bend: Bend,
}

fn rgba(c: Color) -> [f32; 4] {
    [c.r(), c.g(), c.b(), c.a()].map(|v| f32::from(v) / 255.0)
}

fn ellipse(e: Ellipse) -> [f32; 4] {
    [e.centre[0], e.centre[1], e.radii[0], e.radii[1]]
}

impl Lens {
    pub fn face(glass: &LiquidGlass, role: LensFaceRole) -> Lens {
        let face = glass.face(role);
        let s = glass.specular;
        Lens {
            fill: LensFill { inner: color(face.fill), outer: color(face.fill_edge), shape: glass.fill, stops: glass.fill_stops },
            specular: Specular {
                lit: color(face.lit),
                shade: color(face.shade),
                offset: s.offset,
                spread: s.spread,
                blur: s.blur,
                ring: color(face.ring),
                ring_width: s.ring,
                glow: color(face.glow),
                glow_blur: s.glow,
            },
            sheen: Sheen { color: color(face.sheen), shape: glass.sheen, reach: glass.sheen_reach },
            bend: Bend { bevel: glass.bevel.fraction, bevel_min: glass.bevel.min, strength: glass.refraction.fraction, strength_min: glass.refraction.min, strength_max: glass.refraction.max },
        }
    }

    pub fn veil(glass: &LiquidGlass) -> Lens {
        let fill = color(glass.veil.fill);
        let clear = Color::TRANSPARENT;
        Lens {
            fill: LensFill { inner: fill, outer: fill, shape: glass.fill, stops: glass.fill_stops },
            specular: Specular { lit: clear, shade: clear, offset: 0.0, spread: 0.0, blur: 0.0, ring: clear, ring_width: 0.0, glow: clear, glow_blur: 0.0 },
            sheen: Sheen { color: clear, shape: glass.sheen, reach: glass.sheen_reach },
            bend: Bend::NONE,
        }
    }

    pub(crate) fn gpu(&self) -> LensGpu {
        let (f, s, b) = (&self.fill, &self.specular, &self.bend);
        LensGpu {
            fill_in: rgba(f.inner),
            fill_out: rgba(f.outer),
            fill_shape: ellipse(f.shape),
            lit: rgba(s.lit),
            shade: rgba(s.shade),
            ring: rgba(s.ring),
            glow: rgba(s.glow),
            sheen: rgba(self.sheen.color),
            sheen_shape: ellipse(self.sheen.shape),
            stops: [f.stops[0], f.stops[1], self.sheen.reach, 0.0],
            bend: [b.bevel, b.bevel_min, b.strength, b.strength_min],
            edge: [b.strength_max, s.offset, s.spread, s.blur],
            extra: [s.ring_width, s.glow_blur, 0.0, 0.0],
        }
    }
}

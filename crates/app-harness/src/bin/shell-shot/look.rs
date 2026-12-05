use crate::layout::Face;
use scene_marks::{Color, LensId, Shadow, Through};
use scene_render::Lens;
use scene_style::{ColourRole, LensFaceRole, LiquidGlass, Mode, Scale, ShadowLayer, Theme, ThemeInputs, Tokens};

pub const PLAIN: LensId = LensId(0);
pub const STRONG: LensId = LensId(1);
pub const TINT: LensId = LensId(2);
pub const VEIL: LensId = LensId(3);

const AURORA: [[f32; 4]; 3] = [[0.04, -0.06, 330.0, 235.0], [1.04, 1.12, 330.0, 280.0], [0.56, 0.4, 290.0, 200.0]];

pub fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Light => "light",
        Mode::Dark => "dark",
    }
}

pub fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color::rgba(r, g, b, (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

pub fn white(a: f32) -> Color {
    rgba(255, 255, 255, a)
}

#[derive(Clone, Copy, Debug)]
pub struct Ink {
    pub text: Color,
    pub text_2: Color,
    pub text_3: Color,
    pub accent: Color,
    pub sep: Color,
    pub fill_soft: Color,
    pub fill_soft_2: Color,
    pub missing_hatch: Color,
    pub thumb: Color,
    pub close_hover: Color,
}

#[derive(Clone, Copy, Debug)]
pub struct Ground {
    pub canvas: Color,
    pub aurora: [(Color, [f32; 4]); 3],
    pub aurora_blur: f32,
    pub pane_radius: f32,
    pub pane_rim: Color,
    pub map_dim: [f32; 2],
}

#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub mode: Mode,
    pub ink: Ink,
    pub ground: Ground,
    pub glass: LiquidGlass,
}

pub fn shadows(layers: [ShadowLayer; 2]) -> [Shadow; 2] {
    layers.map(|l| Shadow { dx: l.x, dy: l.y, blur: l.blur, spread: l.spread, color: l.colour.into() })
}

fn lerp(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

impl Look {
    pub fn new(mode: Mode, contrast: f32, s: f32) -> Look {
        let theme = Theme::custom(ThemeInputs { contrast, ..ThemeInputs::reference(mode) }).expect("the reference theme derives at every contrast in its range");
        let tokens = Tokens::resolve(&theme, Scale::new(s).expect("a positive scale"));
        let c = |role: ColourRole| -> Color { tokens.colour(role).into() };
        let (aurora, pane_rim, map_dim, thumb) = match mode {
            Mode::Light => ([white(0.92), rgba(150, 176, 208, 0.62), rgba(206, 218, 240, 0.6)], white(0.32), [1.0, 1.0], Color::hex(0xffffff)),
            Mode::Dark => ([rgba(40, 112, 128, 0.42), rgba(44, 72, 152, 0.4), rgba(64, 54, 128, 0.24)], white(0.07), [0.7, 0.9], Color::hex(0xf1f3f6)),
        };
        Look {
            mode,
            ink: Ink {
                text: c(ColourRole::TextPrimary),
                text_2: c(ColourRole::TextSecondary),
                text_3: c(ColourRole::TextTertiary),
                accent: c(ColourRole::Accent),
                sep: c(ColourRole::Hairline),
                fill_soft: c(ColourRole::RowHover),
                fill_soft_2: c(ColourRole::BarTrack),
                missing_hatch: c(ColourRole::MissingHatch),
                thumb,
                close_hover: Color::hex(0xc42b1c),
            },
            ground: Ground {
                canvas: c(ColourRole::SurfaceCanvas),
                aurora: [0, 1, 2].map(|i| (aurora[i], AURORA[i])),
                aurora_blur: 150.0,
                pane_radius: 22.0,
                pane_rim,
                map_dim,
            },
            glass: tokens.lens,
        }
    }

    pub fn face(face: Face) -> LensFaceRole {
        match face {
            Face::Plain => LensFaceRole::Plain,
            Face::Strong => LensFaceRole::Strong,
            Face::Tint => LensFaceRole::Tint,
        }
    }

    pub fn lens_id(face: Face) -> LensId {
        match face {
            Face::Plain => PLAIN,
            Face::Strong => STRONG,
            Face::Tint => TINT,
        }
    }

    pub fn lenses(&self) -> [(LensId, Lens); 4] {
        let g = &self.glass;
        [
            (PLAIN, Lens::face(g, LensFaceRole::Plain)),
            (STRONG, Lens::face(g, LensFaceRole::Strong)),
            (TINT, Lens::face(g, LensFaceRole::Tint)),
            (VEIL, Lens::veil(g)),
        ]
    }

    pub fn frosted(&self) -> Through {
        Through::frosted(self.glass.frost.saturation, self.glass.frost.brightness)
    }

    pub fn dimmed(&self, rgb: [u8; 3]) -> [u8; 3] {
        let [brightness, saturation] = self.ground.map_dim;
        let c = rgb.map(|v| f32::from(v) / 255.0 * brightness);
        let luma = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        c.map(|v| (lerp(luma, v, saturation).clamp(0.0, 1.0) * 255.0).round() as u8)
    }
}

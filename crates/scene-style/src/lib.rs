mod appearance;
mod chrome;
mod colour;
mod gate;
mod generated;
mod glass;
mod motion;
mod palette;
mod scale;
mod theme;
mod tokens;
mod type_scale;

pub use appearance::{Appearance, ChartMotion};
pub use colour::{Colour, HexError, Srgb8, art_lift, art_luminance, art_opaque, contrast_ratio, mark_floor, pack_alpha, relative_luminance};
pub use gate::{GateReport, InkContrast, MarkContrast, PaletteReport, PendingFigure, SurfaceColours, WeakestMark};
pub use generated::*;
pub use glass::{Backdrop, Bevel, Ellipse, Frost, GlassRecipe, GlassTier, LensFace, LensHover, LensSpecular, LiquidGlass, Material, Refraction, ShadowLayer, Veil};
pub use motion::{CubicBezier, Easing, Follower, Motion, Spring};
pub use palette::{Palette, Ramp, RampKind, SERIES_SLOTS, Vision, delta_e};
pub use scale::{ByDensity, Density, Scale, ScaleError};
pub use theme::{FloorTarget, Mode, Theme, ThemeError, ThemeInputs};
pub use tokens::Tokens;
pub use type_scale::{TypeFamily, TypeStyle, Typography};

#[cfg(test)]
mod independent;
#[cfg(test)]
mod tests;

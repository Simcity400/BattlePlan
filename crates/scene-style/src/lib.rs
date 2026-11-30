mod appearance;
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

pub use appearance::{Appearance, ChartMotion, CountryColours};
pub use colour::{Colour, HexError, Srgb8, contrast_ratio, pack_alpha};
pub use gate::{GateReport, InkContrast, MarkContrast, PaletteReport, PendingFigure, SurfaceColours, WeakestMark};
pub use generated::*;
pub use glass::{Backdrop, GlassRecipe, GlassTier, ShadowLayer};
pub use motion::{CubicBezier, Easing, Follower, Motion, Spring};
pub use palette::{Palette, Ramp, RampKind, SERIES_SLOTS, Vision, delta_e};
pub use scale::{ByDensity, Density, Scale, ScaleError};
pub use theme::{FloorTarget, Mode, Theme, ThemeError, ThemeInputs};
pub use tokens::Tokens;
pub use type_scale::TypeStyle;

#[cfg(test)]
mod handed;
#[cfg(test)]
mod tests;

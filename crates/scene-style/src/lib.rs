mod appearance;
mod chrome;
mod colour;
mod gate;
mod generated;
mod glass;
mod library;
pub mod live;
mod motion;
mod palette;
mod scale;
mod theme;
mod tokens;
mod type_scale;

pub use appearance::{Appearance, ChartMotion};
pub use colour::{Colour, HexError, Hsv, Srgb8, ArtContent, art_content, art_lift, art_luminance, art_opaque, art_reaches, contrast_ratio, mark_floor, pack_alpha, text_floor, relative_luminance};
pub use gate::{GateReport, InkContrast, MarkContrast, MarkGround, PaletteReport, PendingFigure, SurfaceColours, WeakestMark};
pub use generated::*;
pub use library::{BackdropStyle, BuiltInTheme, Corners, Overrides, PanelStyle, Pattern, ThemeFonts, ThemeHalf, ThemeKind, ThemeStyle};
pub use glass::{Backdrop, Bevel, Ellipse, FloatingSurface, Frost, GlassRecipe, GlassTier, LensFace, LensHover, LensSpecular, LiquidGlass, Material, Refraction, ShadowLayer, Veil};
pub use motion::{CubicBezier, Easing, Follower, Motion, Spring, glide_step, list_glide_step, scroll_drift_eps, scroll_eps, scroll_tau};
pub use palette::{Palette, Ramp, RampKind, SERIES_SLOTS, Vision, delta_e, series_apart};
pub use scale::{ByDensity, Density, Scale, ScaleError};
pub use theme::{FloorTarget, Mode, Theme, ThemeError, ThemeInputs};
pub use tokens::{PROBE, PROBE_ALTERNATE, Partner, Tokens};
pub use type_scale::{TypeFamily, TypeStyle, Typography};

#[cfg(test)]
mod independent;
#[cfg(test)]
mod live_tests;
#[cfg(test)]
mod tests;
pub const TEXT_FLOOR: f64 = generated::GATE.text;

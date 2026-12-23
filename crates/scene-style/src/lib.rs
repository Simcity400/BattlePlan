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
pub use colour::{Colour, Hsv, Srgb8, ArtContent, art_content, art_lift, art_luminance, art_opaque, art_reaches, contrast_ratio, mark_floor, pack_alpha, text_floor, relative_luminance};
pub use gate::MarkGround;
pub use generated::*;
pub use library::{BackdropStyle, BuiltInTheme, Corners, Overrides, PanelStyle, Pattern, ThemeFonts, ThemeHalf, ThemeKind, ThemeStyle};
pub use glass::{Backdrop, Ellipse, FloatingSurface, GlassTier, LiquidGlass, Material, ShadowLayer};
pub use motion::{CubicBezier, Easing, Follower, Motion, Spring, first_step, glide_step, list_glide_step, scroll_drift_eps, scroll_eps, scroll_tau};
pub use palette::{Palette, Ramp, RampKind, SERIES_SLOTS, Seen, Vision, delta_e};
pub use scale::{Density, Scale};
pub use theme::{Mode, Theme, ThemeInputs};
pub use tokens::{PROBE, Partner, Tokens};
pub use type_scale::{TypeFamily, TypeStyle, Typography};

pub const TEXT_FLOOR: f64 = generated::GATE.text;

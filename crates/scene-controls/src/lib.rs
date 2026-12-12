pub mod chip;
pub mod metrics;
pub mod paint;
pub mod runtime;
pub mod state;

pub use state::{Availability, Toggle};

use scene_style::{ChromeStyle, ColourRole};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Secondary,
    Quiet,
    Danger,
    Link,
}

pub fn ink(c: &ChromeStyle, kind: Kind) -> ColourRole {
    match kind {
        Kind::Primary => c.primary_ink,
        Kind::Secondary => c.button_ink,
        Kind::Quiet => c.quiet_ink,
        Kind::Danger => c.danger_ink,
        Kind::Link => ColourRole::AccentInk,
    }
}

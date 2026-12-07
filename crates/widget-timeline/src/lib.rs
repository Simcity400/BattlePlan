mod axis;
pub mod facts;
mod family;
pub mod layout;
mod marks;

pub(crate) use widget_models::timeline::model;
pub use widget_models::timeline::window;

#[cfg(test)]
mod tests;

pub use family::{Timeline, tooltip};
pub use layout::{Mark, Placed, TimelineLayout, TimelineState, TimelineTarget};
pub use widget_models::timeline::{Span, Zoom};
pub use widget_models::timeline::model::*;

pub mod cadence;
pub mod core;
pub mod page;
pub mod store;

pub use cadence::{Cadence, Clock, STRIDES, cadence, on_grid, stride};
pub use core::{Decision, Delivered, Delivery, Engine, Found, Frame, Progress, Reading, Request, SourceId};
pub use page::{BuiltProgram, FrameStats, Input, Page, Placement, model};
pub use store::{Read, Store};

#[cfg(test)]
mod machine_tests;
#[cfg(test)]
mod review2_tests;
#[cfg(test)]
mod review3_tests;
#[cfg(test)]
mod review_tests;
#[cfg(test)]
mod tests;

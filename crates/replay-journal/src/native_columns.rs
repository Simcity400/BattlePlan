#[cfg(any(feature = "journal", feature = "test-support"))]
mod capture;
#[cfg(any(feature = "journal", feature = "test-support"))]
pub use capture::*;

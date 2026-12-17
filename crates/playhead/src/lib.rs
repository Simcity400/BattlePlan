pub mod changes;
mod clock;
pub mod pages;
mod step;

pub use clock::Clock;
pub use step::{Seeking, Step};

use std::io;

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

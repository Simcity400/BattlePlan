pub mod changes;
mod clock;
pub mod pages;
mod step;

pub use clock::Clock;
pub use step::{Seeking, Step};

pub fn whole_picture_drawn(whole: bool, drawn: Option<replay_data::Hour>, hours: impl std::ops::RangeBounds<replay_data::Hour>) -> bool {
    whole && drawn.is_some_and(|hour| hours.contains(&hour))
}

use std::io;

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

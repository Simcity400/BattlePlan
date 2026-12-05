mod facts;
mod family;
mod layout;
mod list;
mod marks;
mod model;
mod mosaic;
mod ring;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) mod work {
    use std::cell::Cell;
    use std::thread::LocalKey;

    thread_local! {
        pub static VISITS: Cell<usize> = const { Cell::new(0) };
    }

    pub fn add(counter: &'static LocalKey<Cell<usize>>, n: usize) {
        counter.with(|c| c.set(c.get() + n));
    }

    pub fn take(counter: &'static LocalKey<Cell<usize>>) -> usize {
        counter.with(|c| c.replace(0))
    }
}

pub use facts::{AT_LEAST, BELOW_ZERO, EXCEEDS, NEGATIVE, REST, UNSPLIT};
pub use family::{Breakdown, tooltip};
pub use layout::{BreakdownLayout, BreakdownState, Entry, ListArea, ListRow, Mark, Piece, RingGeo, Spoken};
pub use marks::list_key;
pub use model::{BreakdownBuilder, BreakdownDelta, BreakdownModel, BreakdownSpec, BuildError, Comparison, Form, PATH, Tint, Who, child_key, col};

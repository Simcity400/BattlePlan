use engine_allocation as allocation;
pub use event_feed_rows::EventFeedHistoryRow;
use crate::kit::codec::{Decoder, invalid_static as invalid, put_varint};
use crate::kit::display::Step;
use crate::kit::rows::*;
use crate::kit::value::Value;
use crate::{opaque_value, typed_codec};
use std::io;

mod event_feed;
pub mod event_feed_rows;
mod map_event_rows;
pub use map_event_rows::*;
mod map_events;
mod nuclear;
mod nuclear_rows;
pub use nuclear_rows::*;

pub const PARTIAL_INTERVAL: &str = "event ledger first/branch/recovery interval is partial";

#[doc(hidden)]
pub mod ops {
    use super::*;
    crate::row_ops! {
        EventFeedHistory => EventFeedHistoryRow,
        NuclearStrikes => NuclearStrikeRow,
        MapEvents => MapEventsRow,
    }
}

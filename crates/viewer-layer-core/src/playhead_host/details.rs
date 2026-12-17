use super::mirror::Mirrors;
use replay_columnar::manifest::Status;
use replay_data::{Hour, rows::TableId};
use viewer_foundation::tables::Seen;

pub const NOT_READ_BY_THE_MAP: &str = "not read by the map's layers here";

pub fn seen_in(mirrors: Option<&Mirrors>, table: TableId, hour: Hour) -> Seen {
    let Some(mirror) = mirrors.and_then(|mirrors| mirrors.get(table)).filter(|mirror| mirror.head() == Some(hour)) else {
        return Seen::Unavailable(NOT_READ_BY_THE_MAP.to_owned());
    };
    match mirror.status() {
        Some(Status::Complete) => Seen::Complete,
        Some(Status::Truncated { missing }) => Seen::Truncated(missing),
        Some(Status::Unavailable { .. }) => Seen::Unavailable(mirror.reason().unwrap_or_default().to_owned()),
        Some(Status::NotRecorded) | None => Seen::NotRecorded(mirror.capture()),
    }
}

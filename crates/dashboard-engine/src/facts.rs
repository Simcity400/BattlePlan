use dataset::Facts;
use recording::{Line, Reader};
use replay_data::identity::Identity;

pub fn of(reader: &Reader, line: &Line, session: Option<&Identity>, withheld: Option<&str>) -> Facts {
    recording_identities::on_reader(reader, line, session, withheld)
}

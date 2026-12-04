use std::sync::Arc;

use dataset::Facts;
use recording::{Line, Reader};
use recording_facts::commands::{Records, Scanned};
use replay_data::identity::Identity;

pub fn of(reader: &Reader, line: &Line, session: Option<&Identity>, withheld: Option<&str>, records: Arc<Records>) -> Facts {
    let facts = recording_identities::on_reader(reader, line, session, withheld);
    Facts { commands: Arc::new(recording_facts::commands::on_line(reader, line, records, Arc::new(Scanned::default()))), ..facts }
}

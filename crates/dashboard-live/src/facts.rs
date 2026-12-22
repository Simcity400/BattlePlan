use std::sync::Arc;

use dataset::{Facts, Identities};
use dataset::tenures::Tenures;
use recording::{Line, Reader};
use recording_facts::commands::{Records, Scanned};
use replay_identity::Identity;

pub fn of(reader: &Reader, line: &Line, session: Option<&Identity>, withheld: Option<&str>, records: Arc<Records>) -> Facts {
    of_cached(reader, line, session, withheld, records, None, None)
}

pub fn of_cached(
    reader: &Reader,
    line: &Line,
    session: Option<&Identity>,
    withheld: Option<&str>,
    records: Arc<Records>,
    cached_tenures: Option<Tenures>,
    cached_identities: Option<Identities>,
) -> Facts {
    let facts = recording_identities::on_reader_cached(reader, line, session, withheld, cached_tenures, cached_identities);
    Facts { commands: Arc::new(recording_facts::commands::on_line(reader, line, records, Arc::new(Scanned::default()))), ..facts }
}

use std::sync::Arc;

use dataset::Facts;
use recording::{Line, Reader};
use recording_facts::SESSION_FACTS;
use replay_data::identity::Identity;

pub fn of(reader: &Reader, line: &Line, session: Option<&Identity>, withheld: Option<&str>) -> Facts {
    Facts { tenures: Arc::new(recording_facts::tenures(reader, line)), ..recording_facts::facts(reader.facts().shared(SESSION_FACTS), session, withheld) }
}

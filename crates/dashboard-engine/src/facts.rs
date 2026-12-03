use dataset::Facts;
use dataset::session::{self, SESSION_FACTS};
use recording::Reader;

pub fn of(reader: &Reader) -> Facts {
    session::facts(reader.facts().raw(SESSION_FACTS))
}

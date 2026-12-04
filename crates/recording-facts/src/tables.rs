use std::sync::Arc;

use content_reader_layers::content::facts::{Pack, PackSource};
use engine_executable::executable_tables::{self, Tables};
use recording::Reader;

use crate::session::{SESSION_FACTS, SESSION_FACTS_FORMAT};

#[derive(Clone, Copy, Default)]
pub struct Scope(Option<Tables>);

impl Scope {
    pub fn of(reader: &Reader) -> Scope {
        let pack = reader.facts().shared(SESSION_FACTS).filter(|(format, _)| *format == SESSION_FACTS_FORMAT);
        pack.and_then(|(_, pack)| Scope::held(pack).ok()).unwrap_or_default()
    }

    pub fn held(pack: Arc<Vec<u8>>) -> Result<Scope, String> {
        let length = pack.len() as u64;
        let pack = Pack::open(pack as Arc<dyn PackSource>, 0, length).map_err(|error| format!("the recording's game facts cannot be read: {error}"))?;
        pack.tables().map(|tables| Scope(Some(tables)))
    }

    pub fn run<T>(self, work: impl FnOnce() -> T) -> T {
        executable_tables::scope(self.0, work)
    }

    pub fn enter(self) {
        executable_tables::enter(self.0);
    }
}

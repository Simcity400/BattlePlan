pub mod campaign;
pub mod commands;
mod content;
pub mod definitions;
pub mod groups;
pub mod memberships;
pub mod names;
pub mod session;
pub mod tables;
pub mod tenures;
pub mod verification;

#[cfg(test)]
mod memberships_tests;
#[cfg(test)]
mod tests;

pub use content::{Scripting, set_cache_dir};
pub use recording::FactSlice;
pub use session::{Localised, SESSION_FACTS, SESSION_FACTS_FORMAT, facts, facts_from_slice, on_reader};
pub use tables::Scope;
pub use tenures::{refused, tenures};
pub use verification::{WITHHELD, check_verification, partly_withheld, unverified};

use std::any::Any;
use std::sync::{Arc, OnceLock};

pub struct RecordedStack {
    pub content: Arc<content_reader_layers::content::ResolvedContent>,
    pub localisation: Arc<content_reader_localisation::localisation::Localisation>,
    pub language: String,
    pub tables: Option<engine_executable::executable_tables::Tables>,
    kept: OnceLock<Arc<dyn Any + Send + Sync>>,
}

impl RecordedStack {
    fn new(
        content: Arc<content_reader_layers::content::ResolvedContent>,
        localisation: Arc<content_reader_localisation::localisation::Localisation>,
        language: String,
        tables: Option<engine_executable::executable_tables::Tables>,
    ) -> Self {
        Self { content, localisation, language, tables, kept: OnceLock::new() }
    }

    pub fn of(definitions: &dataset::definitions::Definitions) -> Option<Arc<Self>> {
        definitions.recorded_stack()?.downcast::<Self>().ok()
    }

    pub fn kept<T: Any + Send + Sync>(&self, make: impl FnOnce() -> T) -> Option<Arc<T>> {
        let held = self.kept.get_or_init(|| Arc::new(make()) as Arc<dyn Any + Send + Sync>);
        Arc::clone(held).downcast::<T>().ok()
    }
}

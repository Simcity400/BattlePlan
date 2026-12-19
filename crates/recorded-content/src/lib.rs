pub mod verification;

pub use verification::check_verification;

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
    pub fn new(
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

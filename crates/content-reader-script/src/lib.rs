pub mod color_reads;
pub mod effect_keys;
pub mod effect_names;
pub mod equipment_stats;
pub mod idea_fields;
pub mod key_names;
pub mod localization_binding;
pub mod modifiers;
pub mod scope;
pub mod scoped_variable;
pub mod scripted_keys;
pub mod scripted_trigger_grammar;
pub mod native;
pub mod sub_units;
#[cfg(feature = "test-support")]
pub mod test_game;
pub mod trigger_grammar;
pub mod trigger_keys;
pub mod triggers;
pub mod unit_stats;
pub mod variable_builtins;

pub type ExecutableTables = engine_executable::executable_tables::Tables;

pub fn current_tables() -> Option<ExecutableTables> {
    engine_executable::executable_tables::current()
}

pub fn scope_tables<T>(tables: Option<ExecutableTables>, work: impl FnOnce() -> T) -> T {
    engine_executable::executable_tables::scope(tables, work)
}

pub const NO_REGISTRIES: &str = "The recording's trigger and effect registries are unavailable, so its scripts are not read";

fn unread(withheld: &engine_executable::availability::Withheld) -> String {
    format!("{NO_REGISTRIES}: {withheld}")
}

pub fn registries() -> Result<&'static engine_executable::executable_tables::registries::RegistryTables, String> {
    engine_executable::executable_tables::get().registries.as_ref().map_err(unread)
}

pub(crate) fn registry_view<T: Send + Sync + 'static>(
    view: &'static engine_executable::executable_tables::RuntimeTable<T>,
) -> Result<&'static T, String> {
    view.get().map_err(unread)
}

pub fn keywords() -> Result<&'static engine_executable::executable_tables::keywords::KeywordTables, String> {
    engine_executable::executable_tables::get().keywords.as_ref().map_err(ToString::to_string)
}

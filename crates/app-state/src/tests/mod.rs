mod document;
mod library;
mod session;
mod playback;
mod pages;
mod frame;
mod export;
mod files;
mod update;
mod leaving;
mod map;
mod map_settings;
mod notice;
mod settings;
mod input;
mod app;
mod country;
mod choices;
mod script;
mod audit;
mod details;
mod compare;
mod speeds;
mod widgets;
mod keys;

#[test]
fn every_exported_table_names_the_resting_states_of_its_machine() {
    for (name, table, resting) in crate::tables() {
        let states: std::collections::BTreeSet<_> = table.iter().flat_map(|t| [t.from, t.to]).collect();
        assert!(!table.is_empty() && resting.iter().all(|kind| states.contains(kind)), "{name} rests in a state its table never names");
    }
}

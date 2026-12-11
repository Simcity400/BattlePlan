pub mod app;
pub mod compare;
pub mod country;
pub mod details;
pub mod document;
pub mod export;
pub mod files;
pub mod frame;
pub mod input;
pub mod keys;
pub mod layout;
pub mod leaving;
pub mod library;
pub mod look;
pub mod machine;
pub mod map;
pub mod map_settings;
pub mod notice;
pub mod pages;
pub mod playback;
pub mod session;
pub mod settings;
pub mod share;
pub mod snapshot;
pub mod speeds;
pub mod table;
pub mod update;
pub mod widget_defaults;

#[cfg(test)]
mod check;
#[cfg(test)]
mod tests;

pub use machine::{Ignored, Kind, Machine, Outcome, Refusal, Token, Transition};

pub fn tables() -> [(&'static str, &'static [Transition], &'static [&'static str]); 19] {
    fn of<M: Machine>(name: &'static str) -> (&'static str, &'static [Transition], &'static [&'static str]) {
        (name, M::TABLE, M::RESTING)
    }
    [
        of::<session::Slot>("campaign"),
        of::<country::Header>("header country"),
        of::<library::Library>("library"),
        of::<library::Edits>("library edits"),
        of::<document::Persisted<settings::Settings>>("persisted document"),
        of::<playback::Playback>("playback"),
        of::<pages::Pages>("pages"),
        of::<frame::Frames>("widget frames"),
        of::<export::Export>("export"),
        of::<update::Update>("update"),
        of::<leaving::Leaving>("leaving"),
        of::<settings::ThemeEditor>("theme editor"),
        of::<files::FileJobs>("appearance files"),
        of::<input::Input>("input"),
        of::<details::Details>("detail windows"),
        of::<map::Map>("map view"),
        of::<map::PopOut>("pop-out window"),
        of::<notice::Notices>("notices"),
        of::<document::Persisted<session::CampaignNotes>>("campaign notes"),
    ]
}

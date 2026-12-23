use std::path::PathBuf;

pub const UNLOADED_ONE: &str = "A picture could not be loaded from the game installation; the facts beside it are still shown";
pub const UNLOADED_MANY: &str = "pictures could not be loaded from the game installation; the facts beside them are still shown";
pub const NO_GAME_FOLDER: &str = "Game folder not found.";
pub const NO_USER_FOLDER: &str = "Paradox user folder not found.";
pub(crate) const STORED_PREFIX: &str = "stored-image/1/";

pub fn stored(name: &str, short: &str) -> widget_core::art::Art {
    widget_core::art::Art::new(format!("{STORED_PREFIX}{name}"), short)
}

pub fn stored_name(handle: &str) -> Option<&str> {
    handle.strip_prefix(STORED_PREFIX)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Set {
    pub recording: Option<PathBuf>,
    pub game: Option<PathBuf>,
    pub user: Option<PathBuf>,
}

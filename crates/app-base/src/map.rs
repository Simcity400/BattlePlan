pub const IN_POPOUT: &str = "In The Pop-Out Window";
pub(crate) const IN_BATTLE: &str = "In The Battle Window";
pub const IN_TILE: &str = "In Another Tile";
pub const BRING_BACK: &str = "Bring Map Back";
pub const LOADING_MAP: &str = "Loading Map";
pub(crate) const PANE_CUT: &str = "The open game window doesn’t fit here";
pub const EXPAND_TO_INSPECT: &str = "Expand To Inspect";

pub fn cut_note(name: &str) -> String {
    if name.is_empty() { PANE_CUT.to_owned() } else { format!("{name} doesn’t fit here") }
}
pub const SHOW_HERE: &str = "Show Map Here";
pub const POP_OUT: &str = "Pop Out Map";
pub const NEXT_MONITOR: &str = "Move To Next Monitor";
pub const RESTART: &str = "Restart Map";
pub const POPOUT_STOPPED: &str = "The pop-out window stopped";
pub const POPOUT_TITLE: &str = "BattlePlan Map";
pub const STOPPED: &str = "The map stopped";
pub const COULD_NOT_OPEN: &str = "Map Couldn’t Open";
pub const OPEN_FOLDER_SETTINGS: &str = "Open Folder Settings";
pub const SET_UP_MAP: &str = "Set up map";
pub(crate) const BATTLE_MAP_FAILED: &str = "The campaign map couldn’t open, so the battle window can’t show the game";
pub const DEVICE_LOST: &str = "The graphics device was reset, so the map closed.";
pub const NO_MAP_OPEN: &str = "No map is open to export";
pub const NO_SELECTION: &str = "The map wasn’t given this campaign’s chosen history, so it shows none rather than another";

const LOADING_PARTS_SHOWN: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recovery {
    Folders,
    Retry,
}

impl Recovery {
    pub fn label(self) -> &'static str {
        match self {
            Recovery::Folders => SET_UP_MAP,
            Recovery::Retry => crate::chrome_host::TRY_AGAIN,
        }
    }
}

pub fn recovery(game_set: bool, why: &str) -> Recovery {
    use dashboard_core::config::{MISSING_GAME, MISSING_USER};
    if !game_set || why.contains(MISSING_GAME) || why.contains(MISSING_USER) { Recovery::Folders } else { Recovery::Retry }
}

pub fn loading_parts(parts: &[&str]) -> String {
    let title = |part: &str| part.split(' ').map(|word| {
        let mut letters = word.chars();
        letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
    }).collect::<Vec<_>>().join(" ");
    let mut distinct: Vec<&str> = Vec::with_capacity(parts.len());
    for part in parts {
        if !distinct.contains(part) {
            distinct.push(part);
        }
    }
    let shown = if distinct.len() > LOADING_PARTS_SHOWN { LOADING_PARTS_SHOWN - 1 } else { distinct.len() };
    let mut line: Vec<String> = distinct[..shown].iter().map(|part| title(part)).collect();
    if shown < distinct.len() {
        line.push(widget_core::tooltip::more(distinct.len() - shown));
    }
    line.join(", ")
}

pub fn battle_unavailable(map: &app_state::map::MapView, why: String) -> String {
    match map {
        app_state::map::MapView::Failed { why: failure, .. } => format!("{BATTLE_MAP_FAILED}: {failure}"),
        _ => why,
    }
}

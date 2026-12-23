
use app_state::map_settings::VisualMod;
use content_reader_layers::content::visual::{ANOTHER_MAP, InstalledMod, not_shown_reason};

use crate::map_rows::Global;

pub(crate) const VISUAL_MODS: &str = "Visual Mods";
pub const SEARCH: &str = "Find A Mod";
pub(crate) const REFRESH: &str = "Refresh";
pub const READING: &str = "Reading…";
pub const NO_FOLDERS: &str = "Choose your game and Paradox user folders to see installed visual mods.";
pub(crate) const NONE_FOUND: &str = "No Installed Mods";
pub(crate) const NONE_MATCH: &str = "No Matching Mods";
pub const GONE: &str = "No Longer Installed";
pub(crate) const MOD_UNREADABLE: &str = "Mod Unreadable";
pub(crate) const NOT_SHOWN: &str = "Not Shown";
pub(crate) const DIFFERENT_MAP: &str = "Different Map";
pub(crate) const DIFFERENT_MAP_REASON: &str = "Made for a different map than this campaign, so it isn’t drawn.";
pub(crate) const SOME_ART_NOT_SHOWN: &str = "Some Mod Art Not Shown";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Gone,
    Unreadable(String),
}

impl Problem {
    pub fn text(&self) -> &str {
        match self {
            Problem::Gone => GONE,
            Problem::Unreadable(why) => why,
        }
    }
}

pub(crate) fn problem_status(problem: &Problem) -> crate::components::Status<'_> {
    match problem {
        Problem::Gone => crate::components::Status::new(crate::components::StatusTone::Warning, GONE),
        Problem::Unreadable(why) => crate::components::Status::new(crate::components::StatusTone::Warning, MOD_UNREADABLE).details(why),
    }
}
pub(crate) fn not_shown_status(reason: &str) -> crate::components::Status<'_> {
    use crate::components::{Status, StatusTone};
    if reason == ANOTHER_MAP {
        Status::new(StatusTone::Warning, DIFFERENT_MAP).reason(DIFFERENT_MAP_REASON)
    } else {
        Status::new(StatusTone::Warning, NOT_SHOWN).details(reason)
    }
}

pub(crate) fn unattached_status(note: &str) -> crate::components::Status<'_> {
    crate::components::Status::new(crate::components::StatusTone::Warning, SOME_ART_NOT_SHOWN).details(note)
}

pub(crate) const SHOW_NONE: &str = "Show No Visual Mods";
pub(crate) const SHOW_NONE_TITLE: &str = "Show No Visual Mods?";
pub(crate) const SHOW_NONE_ACTION: &str = "Show None";

pub use app_base::ui_types::{ModFolders as Folders, Mods};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub problem: Option<Problem>,
    pub chosen: bool,
    pub not_shown: Option<String>,
    pub twin: Option<String>,
}

fn origin(id: &str) -> String {
    let (from, item) = id.rsplit_once('/').unwrap_or(("", id));
    if from == "workshop" { format!("Workshop {item}") } else { item.trim_end_matches(".mod").to_owned() }
}

pub fn rows(installed: &[InstalledMod], chosen: &[VisualMod], query: &str, notes: &[String]) -> Vec<Row> {
    let query = query.trim().to_lowercase();
    let is_chosen = |id: &str| chosen.iter().any(|held| held.id == id);
    let reason = |id: &str| notes.iter().find_map(|note| not_shown_reason(note, id)).map(str::to_owned);
    let present = installed.iter().map(|found| {
        let chosen = is_chosen(&found.id);
        Row { id: found.id.clone(), name: found.name.clone(), problem: found.problem.clone().map(Problem::Unreadable), chosen, not_shown: chosen.then(|| reason(&found.id)).flatten(), twin: installed.iter().any(|other| other.id != found.id && other.name == found.name).then(|| origin(&found.id)) }
    });
    let gone = chosen.iter().filter(|held| !installed.iter().any(|found| found.id == held.id)).map(|held| Row { id: held.id.clone(), name: held.name.clone(), problem: Some(Problem::Gone), chosen: true, not_shown: None, twin: None });
    present.chain(gone).filter(|row| row.name.to_lowercase().contains(&query)).collect()
}

pub(crate) fn unattached_notes<'a>(notes: &'a [String], chosen: &[VisualMod]) -> Vec<&'a str> {
    notes.iter().filter(|note| !chosen.iter().any(|held| not_shown_reason(note, &held.id).is_some())).map(String::as_str).collect()
}

pub fn toggled(chosen: &[VisualMod], row: &Row) -> Vec<VisualMod> {
    if row.chosen {
        chosen.iter().filter(|held| held.id != row.id).cloned().collect()
    } else {
        chosen.iter().cloned().chain(std::iter::once(VisualMod { id: row.id.clone(), name: row.name.clone() })).collect()
    }
}

pub fn chosen(global: &Global) -> Vec<VisualMod> {
    global.own.visual_mods.clone().unwrap_or_else(|| global.parent.visual_mods.as_deref().map(crate::map_settings::chosen_mods).unwrap_or_default())
}

pub fn count(chosen: usize) -> String {
    if chosen == 0 { "None Enabled".to_owned() } else { format!("{chosen} Enabled") }
}

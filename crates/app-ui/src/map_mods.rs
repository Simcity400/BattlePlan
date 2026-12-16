
use app_state::map_settings::VisualMod;
use content_reader_layers::content::visual::{ANOTHER_MAP, InstalledMod, not_shown_reason};

use crate::map_rows::Global;

pub const VISUAL_MODS: &str = "Visual Mods";
pub const SEARCH: &str = "Find A Mod";
pub const REFRESH: &str = "Refresh";
pub const READING: &str = "Reading…";
pub const NO_FOLDERS: &str = "Choose your game and Paradox user folders to see installed visual mods.";
pub const NONE_FOUND: &str = "No Installed Mods Found.";
pub const NONE_MATCH: &str = "No Matching Installed Mods.";
pub const GONE: &str = "No Longer Installed";
pub const MOD_UNREADABLE: &str = "Mod Unreadable";
pub const NOT_SHOWN: &str = "Not Shown";
pub const DIFFERENT_MAP: &str = "Different Map";
pub const DIFFERENT_MAP_REASON: &str = "Made for a different map than this campaign, so it isn’t drawn.";
pub const SOME_ART_NOT_SHOWN: &str = "Some Mod Art Not Shown";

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

pub fn problem_status(problem: &Problem) -> crate::components::Status<'_> {
    match problem {
        Problem::Gone => crate::components::Status::new(crate::components::StatusTone::Warning, GONE),
        Problem::Unreadable(why) => crate::components::Status::new(crate::components::StatusTone::Warning, MOD_UNREADABLE).details(why),
    }
}
pub fn not_shown_status(reason: &str) -> crate::components::Status<'_> {
    use crate::components::{Status, StatusTone};
    if reason == ANOTHER_MAP {
        Status::new(StatusTone::Warning, DIFFERENT_MAP).reason(DIFFERENT_MAP_REASON)
    } else {
        Status::new(StatusTone::Warning, NOT_SHOWN).details(reason)
    }
}

pub fn unattached_status(note: &str) -> crate::components::Status<'_> {
    crate::components::Status::new(crate::components::StatusTone::Warning, SOME_ART_NOT_SHOWN).details(note)
}

pub const SHOW_NONE: &str = "Show No Visual Mods";
pub const SHOW_NONE_TITLE: &str = "Show No Visual Mods?";
pub const SHOW_NONE_ACTION: &str = "Show None";

pub use app_base::ui_types::{ModFolders as Folders, Mods};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub problem: Option<Problem>,
    pub chosen: bool,
    pub not_shown: Option<String>,
}

pub fn rows(installed: &[InstalledMod], chosen: &[VisualMod], query: &str, notes: &[String]) -> Vec<Row> {
    let query = query.trim().to_lowercase();
    let is_chosen = |id: &str| chosen.iter().any(|held| held.id == id);
    let reason = |id: &str| notes.iter().find_map(|note| not_shown_reason(note, id)).map(str::to_owned);
    let present = installed.iter().map(|found| {
        let chosen = is_chosen(&found.id);
        Row { id: found.id.clone(), name: found.name.clone(), problem: found.problem.clone().map(Problem::Unreadable), chosen, not_shown: chosen.then(|| reason(&found.id)).flatten() }
    });
    let gone = chosen.iter().filter(|held| !installed.iter().any(|found| found.id == held.id)).map(|held| Row { id: held.id.clone(), name: held.name.clone(), problem: Some(Problem::Gone), chosen: true, not_shown: None });
    present.chain(gone).filter(|row| row.name.to_lowercase().contains(&query)).collect()
}

pub fn unattached_notes<'a>(notes: &'a [String], chosen: &[VisualMod]) -> Vec<&'a str> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn found(id: &str, name: &str, problem: Option<&str>) -> InstalledMod {
        InstalledMod { id: id.into(), name: name.into(), recorded_id: String::new(), source: String::new(), problem: problem.map(str::to_owned) }
    }

    #[test]
    fn installed_mods_are_searched_chosen_and_a_chosen_mod_no_longer_installed_is_listed_by_its_name() {
        let installed = [found("mod/a.mod", "Alpha Flags", None), found("mod/b.mod", "Better Portraits", Some("Its folder is missing"))];
        let chosen = [VisualMod { id: "mod/b.mod".into(), name: "Better Portraits".into() }, VisualMod { id: "mod/gone.mod".into(), name: "Gone Fonts".into() }];
        let notes = [format!("Visual mod Better Portraits (mod/b.mod) is not shown: {ANOTHER_MAP}."), "Artwork from visual mods not shown: 1 file(s) could not be loaded, so the recorded artwork is drawn: flag GER.".to_owned()];
        let all = rows(&installed, &chosen, "", &notes);
        assert_eq!(all.iter().map(|row| row.not_shown.as_deref()).collect::<Vec<_>>(), [None, Some(ANOTHER_MAP), None]);
        assert_eq!(unattached_notes(&notes, &chosen), [notes[1].as_str()], "a note about no one chosen mod is listed on its own");
        let twins = [found("mod/a.mod", "Twin", None), found("mod/b.mod", "Twin", None)];
        let both = [VisualMod { id: "mod/b.mod".into(), name: "Twin".into() }, VisualMod { id: "mod/a.mod".into(), name: "Twin".into() }];
        let refused = ["Visual mod Twin (mod/b.mod) is not shown: another selected mod has that name, and the game mounts one mod of a name.".to_owned(), format!("Visual mod Twin (mod/a.mod) is not shown: {ANOTHER_MAP}.")];
        assert_eq!(rows(&twins, &both, "", &refused).iter().map(|row| (row.id.as_str(), row.not_shown.is_some())).collect::<Vec<_>>(), [("mod/a.mod", true), ("mod/b.mod", true)], "each namesake carries its own refusal");
        let renamed = [VisualMod { id: "mod/b.mod".into(), name: "Old Name".into() }];
        let installed_now = [found("mod/b.mod", "New Name", None)];
        assert_eq!(rows(&installed_now, &renamed, "", &refused[..1]).iter().map(|row| row.not_shown.is_some()).collect::<Vec<_>>(), [true], "a renamed mod keeps its refusal");
        assert!(unattached_notes(&refused[..1], &renamed).is_empty(), "and it is not repeated on its own");
        assert_eq!(rows(&twins, &both, "", &refused[..1]).iter().map(|row| (row.id.as_str(), row.not_shown.is_some())).collect::<Vec<_>>(), [("mod/a.mod", false), ("mod/b.mod", true)], "of two namesakes only the refused one is marked");
        assert_eq!(all.iter().map(|row| (row.name.as_str(), row.chosen, row.problem.as_ref().map(Problem::text))).collect::<Vec<_>>(), [
            ("Alpha Flags", false, None),
            ("Better Portraits", true, Some("Its folder is missing")),
            ("Gone Fonts", true, Some(GONE)),
        ]);
        assert_eq!(rows(&installed, &chosen, " flags ", &[]).len(), 1, "the search matches names, ignoring case and spaces");
        let on = toggled(&chosen, &all[0]);
        assert_eq!(on.iter().map(|held| held.id.as_str()).collect::<Vec<_>>(), ["mod/b.mod", "mod/gone.mod", "mod/a.mod"]);
        let off = toggled(&chosen, &all[2]);
        assert_eq!(off, vec![VisualMod { id: "mod/b.mod".into(), name: "Better Portraits".into() }]);
    }

    #[test]
    fn a_refresh_keeps_only_the_answer_it_asked_for() {
        let folders = Folders { game: "game".into(), user: "user".into() };
        let mut mods = Mods::default();
        assert!(mods.wants(&folders));
        mods.ask(folders.clone(), 1);
        mods.ask(folders.clone(), 2);
        mods.take(folders.clone(), 1, Ok(vec![found("mod/old.mod", "Old", None)]));
        assert_eq!(mods, Mods::Reading { folders: folders.clone(), asked: 2 }, "an older read does not land");
        mods.take(folders.clone(), 2, Err("Access is denied.".into()));
        assert_eq!(mods, Mods::Failed { folders: folders.clone(), why: "Access is denied.".into() });
        assert!(!mods.wants(&folders) && mods.wants(&Folders { game: "game".into(), user: "other".into() }));
    }
}

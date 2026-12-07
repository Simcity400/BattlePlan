use std::path::PathBuf;

use app_state::map_settings::{MapChange, MapScope, VisualMod};
use content_reader_layers::content::visual::InstalledMod;
use scene_style::TypeRole;

use crate::components::{Kind, Size};
use crate::menu::Menu;
use crate::icons::Icon;
use crate::map_gear::{Inputs, Scoped};
use crate::chrome::Act;

pub const VISUAL_MODS: &str = "Visual Mods";
pub const SEARCH: &str = "Search Installed Mods";
pub const REFRESH: &str = "Refresh";
pub const READING: &str = "Reading installed mods…";
pub const UNREAD: &str = "Couldn’t refresh installed mods.";
pub const NO_FOLDERS: &str = "Choose your game and Paradox user folders to see installed visual mods.";
pub const NONE_FOUND: &str = "No installed mods found.";
pub const NONE_MATCH: &str = "No matching installed mods.";
pub const GONE: &str = "No longer installed";
pub const SHOW_NONE: &str = "Show No Visual Mods";
pub const SHOW_NONE_TITLE: &str = "Show no visual mods?";
pub const SHOW_NONE_ACTION: &str = "Show None";
pub const RESET_MODS: &str = "Reset Mods";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folders {
    pub game: PathBuf,
    pub user: PathBuf,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Mods {
    #[default]
    Unread,
    Reading { folders: Folders, asked: u64 },
    Read { folders: Folders, mods: Vec<InstalledMod> },
    Failed { folders: Folders, why: String },
}

impl Mods {
    pub fn wants(&self, folders: &Folders) -> bool {
        match self {
            Mods::Unread => true,
            Mods::Reading { folders: held, .. } | Mods::Read { folders: held, .. } | Mods::Failed { folders: held, .. } => held != folders,
        }
    }

    pub fn ask(&mut self, folders: Folders, asked: u64) {
        *self = Mods::Reading { folders, asked };
    }

    pub fn take(&mut self, folders: Folders, asked: u64, result: Result<Vec<InstalledMod>, String>) {
        if !matches!(self, Mods::Reading { folders: held, asked: waiting } if *held == folders && *waiting == asked) {
            return;
        }
        *self = match result {
            Ok(mods) => Mods::Read { folders, mods },
            Err(why) => Mods::Failed { folders, why },
        };
    }

    pub fn installed(&self) -> &[InstalledMod] {
        match self {
            Mods::Read { mods, .. } => mods,
            _ => &[],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub problem: Option<String>,
    pub chosen: bool,
}

pub fn rows(installed: &[InstalledMod], chosen: &[VisualMod], query: &str) -> Vec<Row> {
    let query = query.trim().to_lowercase();
    let is_chosen = |id: &str| chosen.iter().any(|held| held.id == id);
    let present = installed.iter().map(|found| Row { id: found.id.clone(), name: found.name.clone(), problem: found.problem.clone(), chosen: is_chosen(&found.id) });
    let gone = chosen.iter().filter(|held| !installed.iter().any(|found| found.id == held.id)).map(|held| Row { id: held.id.clone(), name: held.name.clone(), problem: Some(GONE.to_owned()), chosen: true });
    present.chain(gone).filter(|row| row.name.to_lowercase().contains(&query)).collect()
}

pub fn toggled(chosen: &[VisualMod], row: &Row) -> Vec<VisualMod> {
    if row.chosen {
        chosen.iter().filter(|held| held.id != row.id).cloned().collect()
    } else {
        chosen.iter().cloned().chain(std::iter::once(VisualMod { id: row.id.clone(), name: row.name.clone() })).collect()
    }
}

pub(crate) fn chosen(scoped: &Scoped) -> Vec<VisualMod> {
    scoped.own.visual_mods.clone().unwrap_or_else(|| scoped.parent.visual_mods.as_deref().map(crate::map_settings::chosen_mods).unwrap_or_default())
}

pub fn count(chosen: usize) -> String {
    if chosen == 0 { "None enabled".to_owned() } else { format!("{chosen} enabled") }
}

pub fn section(m: &mut Menu<'_>, inputs: &Inputs<'_>, scoped: &Scoped, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let chosen = chosen(scoped);
    m.row(c.menu_row_gap, |m| {
        m.group(VISUAL_MODS);
        m.filler();
        m.text(&count(chosen.len()), TypeRole::Label, c.quiet_ink);
    });
    let reach = match scoped.scope {
        MapScope::Global => "every campaign’s maps and widgets",
        MapScope::Campaign(_) => "this recording’s maps and widgets",
        MapScope::Tile(_) => "this map only",
    };
    m.note(&format!("Use installed mods for artwork, fonts and interface text on {reach}. The recording supplies the map geometry and campaign data."));
    let installed = match inputs.mods {
        Mods::Unread => {
            m.note(NO_FOLDERS);
            return;
        }
        Mods::Reading { .. } => {
            m.note(READING);
            return;
        }
        Mods::Failed { why, .. } => {
            if crate::map_gear::failure(m, &format!("{UNREAD} {why}")) {
                acts.push(Act::RefreshVisualMods);
            }
            return;
        }
        Mods::Read { mods, .. } => mods,
    };
    let scope = format!("{:?}", scoped.scope);
    let query_id = egui::Id::new(("visual mod search", scope.as_str()));
    let ctx = m.ctx();
    let mut query = ctx.data(|data| data.get_temp::<String>(query_id)).unwrap_or_default();
    m.row(c.button_gap, |m| {
        if m.button_as(query_id.with("refresh"), Kind::Secondary, Size::Small, Some(Icon::Refresh), REFRESH, true).clicked() {
            acts.push(Act::RefreshVisualMods);
        }
        if !installed.is_empty() && m.field(query_id.with("field"), &mut query, SEARCH, SEARCH, Some(Icon::Search)).changed() {
            ctx.data_mut(|data| data.insert_temp(query_id, query.clone()));
        }
    });
    let shown = rows(installed, &chosen, &query);
    for row in &shown {
        crate::map_gear::line(m, &row.name, TypeRole::Body, |m| {
            let mut on = row.chosen;
            if m.switch(egui::Id::new(("visual mod", scope.as_str(), row.id.as_str())), &mut on, &row.name).changed() {
                acts.push(Act::app(app_state::app::AppEvent::MapChoice(scoped.scope.clone(), MapChange::VisualMods(Some(toggled(&chosen, row))))));
            }
        });
        if let Some(problem) = &row.problem {
            m.note(problem);
        }
    }
    if shown.is_empty() {
        m.note(if query.trim().is_empty() { NONE_FOUND } else { NONE_MATCH });
    }
    inherit(m, scoped, &chosen, acts);
}

fn inherit(m: &mut Menu<'_>, scoped: &Scoped, chosen: &[VisualMod], acts: &mut Vec<Act>) {
    if scoped.own.visual_mods.is_none() {
        return;
    }
    let clear = || Act::app(app_state::app::AppEvent::MapChoice(scoped.scope.clone(), MapChange::VisualMods(None)));
    let opener = if scoped.scope == MapScope::Global { SHOW_NONE.to_owned() } else { format!("Use {} for mods", scoped.parent_label) };
    let key = egui::Id::new(("visual mods reset", format!("{:?}", scoped.scope)));
    let names: Vec<String> = chosen.iter().map(|held| held.name.clone()).collect();
    let list = names.join(", ");
    let (title, detail, action) = match scoped.scope {
        MapScope::Global => (SHOW_NONE_TITLE.to_owned(), format!("{list} {} showing over every campaign’s maps and widgets. Mods chosen for a campaign or map widget stay.", if names.len() == 1 { "stops" } else { "stop" }), SHOW_NONE_ACTION),
        _ => (format!("Use {} for mods?", scoped.parent_label), format!("{list}, chosen here, {} cleared, and these maps show the mods from {}.", if names.len() == 1 { "is" } else { "are" }, scoped.parent_label), RESET_MODS),
    };
    let asked = (!chosen.is_empty()).then_some(crate::map_gear::Ask { title: &title, detail: &detail, action });
    match crate::map_gear::ask(m, key, &opener, None, asked) {
        Some(crate::map_gear::Asked::Confirmed) => acts.push(clear()),
        Some(crate::map_gear::Asked::Pressed) if chosen.is_empty() => acts.push(clear()),
        _ => {}
    }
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
        let all = rows(&installed, &chosen, "");
        assert_eq!(all.iter().map(|row| (row.name.as_str(), row.chosen, row.problem.as_deref())).collect::<Vec<_>>(), [
            ("Alpha Flags", false, None),
            ("Better Portraits", true, Some("Its folder is missing")),
            ("Gone Fonts", true, Some(GONE)),
        ]);
        assert_eq!(rows(&installed, &chosen, " flags ").len(), 1, "the search matches names, ignoring case and spaces");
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

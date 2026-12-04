use std::path::PathBuf;

use app_state::app::App;
use app_state::map_settings::{MapChange, MapScope, VisualMod};
use content_reader_layers::content::visual::InstalledMod;
use egui::{Align, Layout, Ui};
use scene_style::TypeRole;

use crate::components::{self as kit_ui, Kind, Kit, Size};
use crate::icons::Icon;
use crate::map_gear::{Inputs, Scoped};
use crate::chrome::Act;

pub const VISUAL_MODS: &str = "Visual mods";
pub const SEARCH: &str = "Search installed mods";
pub const REFRESH: &str = "Refresh";
pub const READING: &str = "Reading installed mods…";
pub const UNREAD: &str = "Couldn’t refresh installed mods.";
pub const NO_FOLDERS: &str = "Choose your game and Paradox user folders to see installed visual mods.";
pub const NONE_FOUND: &str = "No installed mods found.";
pub const NONE_MATCH: &str = "No matching installed mods.";
pub const GONE: &str = "No longer installed";
pub const SHOW_NONE: &str = "Show no visual mods";
pub const SHOW_NONE_TITLE: &str = "Show no visual mods?";
pub const SHOW_NONE_ACTION: &str = "Show none";
pub const RESET_MODS: &str = "Reset mods";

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

fn chosen(scoped: &Scoped) -> Vec<VisualMod> {
    scoped.own.visual_mods.clone().unwrap_or_else(|| scoped.parent.visual_mods.as_deref().map(crate::map_settings::chosen_mods).unwrap_or_default())
}

pub fn count(chosen: usize) -> String {
    if chosen == 0 { "None enabled".to_owned() } else { format!("{chosen} enabled") }
}

pub fn section(ui: &mut Ui, kit: &Kit, _app: &App, inputs: &Inputs<'_>, scoped: &Scoped, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let chosen = chosen(scoped);
    ui.horizontal(|ui| {
        kit_ui::group(ui, kit, VISUAL_MODS);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(kit.text(count(chosen.len()), TypeRole::Label, c.quiet_ink));
        });
    });
    let reach = match scoped.scope {
        MapScope::Global => "every campaign’s maps and widgets",
        MapScope::Campaign(_) => "this recording’s maps and widgets",
        MapScope::Tile(_) => "this map only",
    };
    ui.add(egui::Label::new(kit.text(format!("Use installed mods for artwork, fonts and interface text on {reach}. The recording supplies the map geometry and campaign data."), TypeRole::Label, c.quiet_ink)).wrap());
    let installed = match inputs.mods {
        Mods::Unread => {
            ui.label(kit.text(NO_FOLDERS, TypeRole::Label, c.quiet_ink));
            return;
        }
        Mods::Reading { .. } => {
            ui.label(kit.text(READING, TypeRole::Label, c.quiet_ink));
            return;
        }
        Mods::Failed { why, .. } => {
            if kit_ui::notice(ui, kit, kit_ui::Severity::Error, &format!("{UNREAD} {why}"), Some(crate::chrome::TRY_AGAIN)) {
                acts.push(Act::RefreshVisualMods);
            }
            return;
        }
        Mods::Read { mods, .. } => mods,
    };
    let query_id = egui::Id::new(("visual mod search", format!("{:?}", scoped.scope)));
    let mut query = ui.data(|data| data.get_temp::<String>(query_id)).unwrap_or_default();
    ui.horizontal(|ui| {
        if kit_ui::button_with_icon(ui, kit, false, Size::Small, Icon::Refresh, REFRESH).clicked() {
            acts.push(Act::RefreshVisualMods);
        }
        if !installed.is_empty() && kit_ui::field(ui, kit, &mut query, SEARCH, query_id.with("field")).changed() {
            ui.data_mut(|data| data.insert_temp(query_id, query.clone()));
        }
    });
    let shown = rows(installed, &chosen, &query);
    for row in &shown {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(kit.text(row.name.as_str(), TypeRole::Body, c.overlay_ink));
                if let Some(problem) = &row.problem {
                    ui.label(kit.text(problem.as_str(), TypeRole::Label, c.quiet_ink));
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut on = row.chosen;
                if kit_ui::switch(ui, kit, &mut on, &row.name).changed() {
                    acts.push(Act::app(app_state::app::AppEvent::MapChoice(scoped.scope.clone(), MapChange::VisualMods(Some(toggled(&chosen, row))))));
                }
            });
        });
    }
    if shown.is_empty() {
        ui.label(kit.text(if query.trim().is_empty() { NONE_FOUND } else { NONE_MATCH }, TypeRole::Label, c.quiet_ink));
    }
    inherit(ui, kit, scoped, &chosen, acts);
}

fn inherit(ui: &mut Ui, kit: &Kit, scoped: &Scoped, chosen: &[VisualMod], acts: &mut Vec<Act>) {
    let c = &kit.c;
    if scoped.own.visual_mods.is_none() {
        return;
    }
    let clear = || Act::app(app_state::app::AppEvent::MapChoice(scoped.scope.clone(), MapChange::VisualMods(None)));
    let opener = if scoped.scope == MapScope::Global { SHOW_NONE.to_owned() } else { format!("Use {} for mods", scoped.parent_label) };
    let key = egui::Id::new(("visual mods reset", format!("{:?}", scoped.scope)));
    let confirming = ui.data(|data| data.get_temp::<bool>(key)).unwrap_or(false);
    if !confirming {
        if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, &opener).clicked() {
            if chosen.is_empty() {
                acts.push(clear());
            } else {
                ui.data_mut(|data| data.insert_temp(key, true));
            }
        }
        return;
    }
    let names: Vec<String> = chosen.iter().map(|held| held.name.clone()).collect();
    let list = names.join(", ");
    let (title, detail, action) = match scoped.scope {
        MapScope::Global => (SHOW_NONE_TITLE.to_owned(), format!("{list} {} showing over every campaign’s maps and widgets. Mods chosen for a campaign or map widget stay.", if names.len() == 1 { "stops" } else { "stop" }), SHOW_NONE_ACTION),
        _ => (format!("Use {} for mods?", scoped.parent_label), format!("{list}, chosen here, {} cleared, and these maps show the mods from {}.", if names.len() == 1 { "is" } else { "are" }, scoped.parent_label), RESET_MODS),
    };
    ui.label(kit.text(title, TypeRole::BodyStrong, c.overlay_ink));
    ui.add(egui::Label::new(kit.text(detail, TypeRole::Label, c.quiet_ink)).wrap());
    ui.horizontal(|ui| {
        if kit_ui::button(ui, kit, Kind::Primary, Size::Small, action).clicked() {
            acts.push(clear());
            ui.data_mut(|data| data.remove::<bool>(key));
        }
        if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, crate::map_gear::CANCEL).clicked() {
            ui.data_mut(|data| data.remove::<bool>(key));
        }
    });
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

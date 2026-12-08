
use app_state::map_settings::{MapChange, MapScope, VisualMod};
use content_reader_layers::content::visual::InstalledMod;
use scene_style::TypeRole;

use crate::components::{Kind, Size};
use crate::menu::Menu;
use crate::icons::Icon;
use crate::map_gear::{Inputs, Scoped};
use crate::chrome::Act;

pub const VISUAL_MODS: &str = "Visual Mods";
pub const SEARCH: &str = "Find A Mod";
pub const REFRESH: &str = "Refresh";
pub const READING: &str = "Reading…";
pub const UNREAD: &str = "Couldn’t refresh installed mods.";
pub const NO_FOLDERS: &str = "Choose your game and Paradox user folders to see installed visual mods.";
pub const NONE_FOUND: &str = "No Installed Mods Found.";
pub const NONE_MATCH: &str = "No Matching Installed Mods.";
pub const GONE: &str = "No Longer Installed";
pub const SHOW_NONE: &str = "Show No Visual Mods";
pub const SHOW_NONE_TITLE: &str = "Show no visual mods?";
pub const SHOW_NONE_ACTION: &str = "Show None";
pub const RESET_MODS: &str = "Reset Mods";

pub use app_base::ui_types::{ModFolders as Folders, Mods};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub problem: Option<String>,
    pub chosen: bool,
}

pub fn rows_of(installed: &[InstalledMod], chosen: &[VisualMod], query: &str) -> Vec<Row> {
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

pub fn chosen(scoped: &Scoped) -> Vec<VisualMod> {
    scoped.own.visual_mods.clone().unwrap_or_else(|| scoped.parent.visual_mods.as_deref().map(crate::map_settings::chosen_mods).unwrap_or_default())
}

pub fn count(chosen: usize) -> String {
    if chosen == 0 { "None Enabled".to_owned() } else { format!("{chosen} Enabled") }
}

pub fn section(m: &mut Menu<'_>, inputs: &Inputs<'_>, scoped: &Scoped, acts: &mut Vec<Act>) {
    let chosen = chosen(scoped);
    let rows = crate::map_gear::inset(m, |m| head(m, inputs, scoped, &chosen, acts));
    let Some((installed, scope, query)) = rows else { return };
    let shown = rows_of(installed, &chosen, &query);
    for row in &shown {
        let flip = m.setting_row(&row.name, crate::menu::build::Height::Row, |m| m.switch(egui::Id::new(("visual mod", scope.as_str(), row.id.as_str())), row.chosen, &row.name, crate::components::Availability::Open));
        if flip.to.is_some() {
            acts.push(Act::app(app_state::app::AppEvent::MapChoice(scoped.scope.clone(), MapChange::VisualMods(Some(toggled(&chosen, row))))));
        }
        if let Some(problem) = &row.problem {
            crate::map_gear::inset(m, |m| m.note(problem));
        }
    }
    crate::map_gear::inset(m, |m| {
        if shown.is_empty() {
            m.note(if query.trim().is_empty() { NONE_FOUND } else { NONE_MATCH });
        }
        inherit(m, scoped, &chosen, acts);
    });
}

fn head<'a>(m: &mut Menu<'_>, inputs: &Inputs<'a>, scoped: &Scoped, chosen: &[VisualMod], acts: &mut Vec<Act>) -> Option<(&'a [InstalledMod], String, String)> {
    let c = m.kit.c;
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
            return None;
        }
        Mods::Reading { .. } => {
            m.note(READING);
            return None;
        }
        Mods::Failed { why, .. } => {
            if crate::map_gear::failure(m, &format!("{UNREAD} {why}")) {
                acts.push(Act::RefreshVisualMods);
            }
            return None;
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
        if !installed.is_empty() {
            let search = m.boxed(crate::menu::build::grow(crate::menu::build::column(0.0)), |m| m.search(query_id.with("field"), &mut query, SEARCH, SEARCH, ""));
            if search.field.changed() || search.cleared {
                ctx.data_mut(|data| data.insert_temp(query_id, query.clone()));
            }
        }
    });
    Some((installed, scope, query))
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
        let all = rows_of(&installed, &chosen, "");
        assert_eq!(all.iter().map(|row| (row.name.as_str(), row.chosen, row.problem.as_deref())).collect::<Vec<_>>(), [
            ("Alpha Flags", false, None),
            ("Better Portraits", true, Some("Its folder is missing")),
            ("Gone Fonts", true, Some(GONE)),
        ]);
        assert_eq!(rows_of(&installed, &chosen, " flags ").len(), 1, "the search matches names, ignoring case and spaces");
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

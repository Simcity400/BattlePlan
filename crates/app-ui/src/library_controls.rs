use std::path::{Path, PathBuf};

use app_state::app::{App, AppEvent};
use app_state::library::{EditsEvent, Job, Task};
use app_state::session::{CampaignEvent, RecordingId, Role};
use egui::{Id, Ui};
use scene_style::{SpaceRole, TypeRole};

use crate::chrome::Act;
use crate::components::{self as kit_ui, AnchorRect, Kind, Kit, MenuItem, Size};
use crate::icons::Icon;

pub const RENAME: &str = "Rename";
pub const CHANGE_FLAG: &str = "Change Flag";
pub const SHOWN_FLAG: &str = "Use The Shown Country’s Flag";
pub const UNLOAD: &str = "Unload";
pub const CAMPAIGN_NAME: &str = "Campaign Name";
pub const CAMPAIGN_ACTIONS: &str = "Campaign Actions";
pub const CAMPAIGN_FLAG: &str = "Campaign Flag";
pub use app_base::library_ops::{FLAGS, NAME_REFUSED, NOT_A_CAMPAIGN, NOT_A_RECORDING, RECORDER_SAVING, RECORDER_WRITING};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    Recover(Failure),
    Rename,
    ChangeFlag,
    ShownFlag,
    Unload,
}

impl RowAction {
    fn item(self) -> MenuItem<'static> {
        match self {
            RowAction::Recover(failure) => {
                let (label, event) = crate::chrome::open_recovery(failure == Failure::Gone);
                MenuItem::new(label).icon(if event == CampaignEvent::Retry { Icon::Refresh } else { Icon::Close })
            }
            RowAction::Rename => MenuItem::new(RENAME).icon(Icon::Edit).key(Some(app_state::keys::RENAME_KEY)),
            RowAction::ChangeFlag => MenuItem::new(CHANGE_FLAG).icon(Icon::Flag),
            RowAction::ShownFlag => MenuItem::new(SHOWN_FLAG).icon(Icon::Refresh),
            RowAction::Unload => MenuItem::new(UNLOAD).icon(Icon::Close).ruled(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Unreadable,
    Gone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub path: PathBuf,
    pub name: String,
    pub recording: Option<RecordingId>,
    pub role: Option<Role>,
    pub failed: Option<Failure>,
    pub opening: bool,
    pub open: bool,
    pub shown: bool,
    pub flagged: bool,
}

pub fn actions(row: &Row, busy: bool) -> Vec<RowAction> {
    let mut out = Vec::new();
    if let (Some(failure), Some(_)) = (row.failed, row.role) {
        out.push(RowAction::Recover(failure));
    }
    if !row.opening && !busy && row.recording.is_some() && row.failed != Some(Failure::Gone) {
        out.push(RowAction::Rename);
    }
    if row.open && row.role.is_some() {
        if row.shown && !busy && row.recording.is_some() {
            out.push(RowAction::ChangeFlag);
        }
        if row.flagged && !busy && row.recording.is_some() {
            out.push(RowAction::ShownFlag);
        }
        out.push(RowAction::Unload);
    }
    out
}

fn menu_id() -> Id {
    Id::new("campaign actions menu")
}

fn rename_id() -> Id {
    Id::new("campaign rename")
}

pub fn flag_popover_id() -> Id {
    Id::new("campaign flag popover")
}

#[derive(Clone, Debug)]
struct Renaming {
    row: Row,
    draft: String,
    selected: bool,
}

pub fn begin_rename(ctx: &egui::Context, row: &Row) {
    ctx.data_mut(|data| data.insert_temp(rename_id(), Renaming { row: row.clone(), draft: row.name.clone(), selected: false }));
}

pub fn renaming(ctx: &egui::Context, path: &Path) -> bool {
    ctx.data(|data| data.get_temp::<Renaming>(rename_id())).is_some_and(|renaming| renaming.row.path == path)
}

pub fn row_input(ui: &Ui, response: &egui::Response, row: &Row, busy: bool) {
    let ctx = ui.ctx();
    let offered = actions(row, busy);
    let mut anchor = None;
    if response.secondary_clicked() {
        anchor = Some(egui::Rect::from_min_size(response.interact_pointer_pos().unwrap_or(response.rect.left_bottom()), egui::Vec2::ZERO));
    }
    if response.has_focus() {
        let (keyed, rename) = ui.input_mut(|input| (input.consume_key(egui::Modifiers::SHIFT, egui::Key::F10), input.consume_key(egui::Modifiers::NONE, egui::Key::F2)));
        if keyed {
            anchor = Some(response.rect);
        }
        if rename && offered.contains(&RowAction::Rename) {
            begin_rename(ctx, row);
        }
    }
    if let Some(anchor) = anchor.filter(|_| !offered.is_empty()) {
        ctx.data_mut(|data| data.insert_temp(menu_id(), (row.clone(), anchor)));
        kit_ui::popover_open(ctx, menu_id(), Some(response.id));
    }
}

pub fn rename_field(ui: &mut Ui, kit: &Kit, acts: &mut Vec<Act>) {
    let ctx = ui.ctx().clone();
    let Some(mut renaming) = ctx.data(|data| data.get_temp::<Renaming>(rename_id())) else { return };
    let c = &kit.c;
    let id = rename_id().with("field");
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), c.campaign_row_height), egui::Sense::hover());
    let inner = rect.shrink2(egui::vec2(c.nav_row_pad_x, kit.space(SpaceRole::Xs)));
    let field = ui.put(inner, |ui: &mut Ui| kit_ui::field(ui, kit, &mut renaming.draft, CAMPAIGN_NAME, id));
    if !renaming.selected {
        field.request_focus();
        if let Some(mut state) = egui::TextEdit::load_state(&ctx, id) {
            let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(renaming.draft.chars().count()));
            state.cursor.set_char_range(Some(all));
            state.store(&ctx, id);
            renaming.selected = true;
        }
    }
    let escaped = ui.input(|input| input.key_pressed(egui::Key::Escape));
    if renaming.selected && field.lost_focus() {
        ctx.data_mut(|data| data.remove::<Renaming>(rename_id()));
        let name = renaming.draft.trim();
        if !escaped
            && !name.is_empty()
            && name != renaming.row.name
            && let Some(recording) = renaming.row.recording.clone()
        {
            acts.push(Act::app(AppEvent::Edits(EditsEvent::Do(Job::Rename { recording, path: renaming.row.path.clone(), name: name.to_owned() }))));
        }
        return;
    }
    ctx.data_mut(|data| data.insert_temp(rename_id(), renaming));
}

pub fn menus(ctx: &egui::Context, kit: &Kit, app: &App, countries: &[crate::header::Country], acts: &mut Vec<Act>) {
    if kit_ui::popover_is_open(ctx, menu_id())
        && let Some((row, anchor)) = ctx.data(|data| data.get_temp::<(Row, egui::Rect)>(menu_id()))
    {
        let offered = actions(&row, app.edits().busy());
        let items: Vec<MenuItem<'_>> = offered.iter().map(|action| action.item()).collect();
        let out = kit_ui::context_menu(ctx, kit, menu_id(), AnchorRect::of(anchor), CAMPAIGN_ACTIONS, &items);
        if let Some(action) = out.chosen.and_then(|at| offered.get(at).copied()) {
            match (action, row.role, row.recording.clone()) {
                (RowAction::Recover(failure), Some(role), _) => acts.push(Act::app(AppEvent::Campaign(role, crate::chrome::open_recovery(failure == Failure::Gone).1))),
                (RowAction::Rename, ..) => begin_rename(ctx, &row),
                (RowAction::ChangeFlag, _, Some(_)) => {
                    ctx.data_mut(|data| data.insert_temp(flag_popover_id(), (row.clone(), anchor)));
                    kit_ui::popover_open(ctx, flag_popover_id(), None);
                }
                (RowAction::ShownFlag, _, Some(recording)) => acts.push(Act::app(AppEvent::Edits(EditsEvent::Do(Job::Flag { recording, tag: None })))),
                (RowAction::Unload, Some(role), _) => acts.push(Act::app(AppEvent::Campaign(role, CampaignEvent::Close))),
                _ => {}
            }
        }
        if out.closed {
            kit_ui::popover_close(ctx, menu_id(), false);
        }
    }
    if kit_ui::popover_is_open(ctx, flag_popover_id())
        && let Some((row, anchor)) = ctx.data(|data| data.get_temp::<(Row, egui::Rect)>(flag_popover_id()))
        && let Some(recording) = row.recording
    {
        flag_picker(ctx, kit, app.edits().flag(&recording), AnchorRect::of(anchor), countries, &mut |tag| {
            acts.push(Act::app(AppEvent::Edits(EditsEvent::Do(Job::Flag { recording: recording.clone(), tag: Some(tag) }))));
        });
    }
}

fn flag_picker(ctx: &egui::Context, kit: &Kit, chosen: Option<&str>, anchor: AnchorRect, countries: &[crate::header::Country], choose: &mut dyn FnMut(String)) {
    use crate::components::picker::{self, PickerAction, PickerConfig};
    let id = flag_popover_id();
    let mut entries: Vec<_> = countries.iter().map(|country| picker::country_entry(country, chosen == Some(country.tag.as_str()))).collect();
    entries.sort_by_key(|entry| !entry.selected);
    let config = kit_ui::PopoverConfig::new(id, anchor, CAMPAIGN_FLAG)
        .align(kit_ui::PopoverAlign::Start)
        .min_width(kit.c.country_menu_width)
        .padding(egui::Vec2::splat(kit.menu.picker_pad))
        .opener(kit_ui::popover_opener(ctx, id));
    let out = crate::menu::popover(ctx, kit, config, |m| {
        let c = m.kit.c;
        m.boxed(taffy::Style { padding: crate::menu::build::pad(c.picker_row_pad_x, m.kit.menu.pad_y), ..crate::menu::build::row(0.0) }, |m| m.group(CAMPAIGN_FLAG));
        let picked = picker::picker(
            m,
            PickerConfig {
                id: id.with("list"),
                search_label: crate::header::FIND_COUNTRY,
                search_placeholder: crate::header::FIND_COUNTRY,
                max_height: kit.c.picker_list_max_height,
                multi: false,
                loading: false,
                error: None,
                empty_message: crate::popovers::NO_COUNTRIES_HERE,
                no_match: picker::NO_MATCHING_COUNTRIES,
                gone: &[],
                autofocus_search: true,
                head: None,
                retry: false,
            },
            &entries,
        );
        if let Some(PickerAction::Choose(tag)) = picked {
            choose(tag);
            m.scope.close();
        }
    });
    if out.closed {
        kit_ui::popover_close(ctx, id, false);
    }
}

pub fn edit_line(ui: &mut Ui, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let (text, detail, retry) = match app.edits().task() {
        Task::Failed { job, why } => (job.failed(), Some(why.as_str()), true),
        Task::Warned { why } => (why.as_str(), None, false),
        Task::Idle | Task::Running { .. } => return,
    };
    egui::Frame::new().inner_margin(Kit::margin(c.nav_row_pad_x, kit.space(SpaceRole::Xs))).show(ui, |ui| {
        ui.add(egui::Label::new(kit.text(text, c.nav_detail_font, if retry { c.negative_ink } else { c.quiet_ink })).wrap());
        if let Some(detail) = detail {
            ui.add(egui::Label::new(kit.text(detail, TypeRole::Label, c.quiet_ink)).wrap());
        }
        ui.add_space(kit.menu.compact_pad);
        ui.horizontal(|ui| {
            if retry && kit_ui::button(ui, kit, Kind::Secondary, Size::Small, crate::chrome::TRY_AGAIN).clicked() {
                acts.push(Act::app(AppEvent::Edits(EditsEvent::Retry)));
            }
            if kit_ui::button(ui, kit, Kind::Quiet, Size::Small, crate::chrome::DISMISS).clicked() {
                acts.push(Act::app(AppEvent::Edits(EditsEvent::Dismiss)));
            }
        });
    });
}

pub use app_base::library_ops::{campaign_id, flags, recording_of, rename, run, set_flag};

#[cfg(test)]
mod tests {
    use super::*;

    const CAMPAIGN: &str = "00000000-0000-4000-8000-000000000000";

    fn row() -> Row {
        Row { path: PathBuf::from("Germany 1936.battleplan"), name: "Germany 1936".into(), recording: Some(recording_of(CAMPAIGN)), role: None, failed: None, opening: false, open: false, shown: false, flagged: false }
    }

    #[test]
    fn the_row_menu_offers_what_the_row_can_do() {
        use RowAction::*;
        assert_eq!(actions(&row(), false), [Rename], "a library row can be renamed");
        assert_eq!(actions(&Row { recording: None, ..row() }, false), [], "a file whose campaign was not read offers nothing");
        assert_eq!(actions(&row(), true), [], "nothing while another change runs");
        let open = Row { role: Some(Role(0)), open: true, ..row() };
        assert_eq!(actions(&open, false), [Rename, Unload], "an open campaign that is not shown cannot list its countries for a flag");
        assert_eq!(actions(&Row { shown: true, ..open.clone() }, false), [Rename, ChangeFlag, Unload]);
        assert_eq!(actions(&Row { shown: true, flagged: true, ..open }, false), [Rename, ChangeFlag, ShownFlag, Unload], "the shown country's flag is offered only while a flag is chosen");
        assert_eq!(actions(&Row { role: Some(Role(1)), failed: Some(Failure::Unreadable), ..row() }, false), [Recover(Failure::Unreadable), Rename], "a campaign that failed to open can be tried again");
        assert_eq!(actions(&Row { role: Some(Role(1)), failed: Some(Failure::Gone), ..row() }, false), [Recover(Failure::Gone)], "a file that is not there any more can only leave the list, never be tried again or renamed");
        for failure in [Failure::Unreadable, Failure::Gone] {
            let (label, event) = crate::chrome::open_recovery(failure == Failure::Gone);
            let (shown, recover) = crate::chrome::open_failure("why", failure == Failure::Gone);
            assert_eq!((shown.action, &recover), (Some(label), &event), "the row and its menu offer one remedy from one source");
            assert_eq!(Recover(failure).item().label, label);
        }
        assert_eq!(actions(&Row { role: Some(Role(1)), opening: true, ..row() }, false), [], "nothing is renamed while it opens");
    }

    #[test]
    fn the_rename_field_saves_on_enter_and_cancels_on_escape() {
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 200.0));
        let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        let frame = |events: Vec<egui::Event>| {
            let mut acts = Vec::new();
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| rename_field(ui, &kit, &mut acts));
            out.textures_delta.clear();
            acts
        };
        let path = row().path;
        begin_rename(&ctx, &row());
        assert!(renaming(&ctx, &path));
        frame(Vec::new());
        frame(Vec::new());
        let acts = frame(vec![egui::Event::Text("Plan Z".into()), key(egui::Key::Enter)]);
        assert_eq!(acts, [Act::app(AppEvent::Edits(EditsEvent::Do(Job::Rename { recording: recording_of(CAMPAIGN), path: path.clone(), name: "Plan Z".into() })))], "Enter saves the typed name over the old one");
        assert!(!renaming(&ctx, &path), "and the row returns");
        begin_rename(&ctx, &row());
        frame(Vec::new());
        frame(Vec::new());
        assert_eq!(frame(vec![egui::Event::Text("Thrown away".into()), key(egui::Key::Escape)]), [], "Escape keeps the old name");
        assert!(!renaming(&ctx, &path));
        begin_rename(&ctx, &row());
        frame(Vec::new());
        frame(Vec::new());
        assert_eq!(frame(vec![key(egui::Key::Enter)]), [], "the same name is not a rename");
    }

}

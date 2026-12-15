use std::path::PathBuf;

use app_state::app::{App, AppEvent};
use app_state::library::{EditsEvent, Job};
use app_state::session::{CampaignEvent, RecordingId, Role};
use egui::{Id, Ui};
use scene_style::SpaceRole;

use crate::chrome::Act;
use crate::components::{self as kit_ui, AnchorRect, Kit, MenuItem};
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
    Remove,
    Pin(bool),
    Rename,
    ChangeFlag,
    ShownFlag,
    Unload,
}

impl RowAction {
    fn item(self) -> MenuItem<'static> {
        match self {
            RowAction::Recover(failure) => MenuItem::new(failure.label()).icon(failure.icon()),
            RowAction::Remove => MenuItem::new(crate::chrome::REMOVE_FROM_LIST).icon(Icon::Close),
            RowAction::Pin(pin) => MenuItem::new(if pin { "Pin Campaign" } else { "Unpin Campaign" }).icon(Icon::Pin),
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
    Choose,
    Check,
    Download,
    Reopen,
    Updates,
}

impl Failure {
    pub fn of(app: &App, why: &str, gone: bool) -> Self {
        use app_base::chrome_host::{DEVELOPMENT_BUILD, NEWER_FORMAT, NOT_A_RECORDING as INVALID, WRONG_FILE_TYPE};
        use app_state::update::{Offer, Updating};
        match why {
            _ if gone => Self::Gone,
            INVALID | WRONG_FILE_TYPE | DEVELOPMENT_BUILD => Self::Choose,
            NEWER_FORMAT => match app.update().state() {
                Updating::Idle | Updating::NoStableRelease | Updating::CheckFailed { .. } | Updating::UpToDate { .. } => Self::Check,
                Updating::Available { offer: Offer::Update, .. } | Updating::DownloadFailed { offer: Offer::Update, .. } => Self::Download,
                Updating::Downloaded { offer: Offer::Update, .. } | Updating::InstallFailed { offer: Offer::Update, .. } => Self::Reopen,
                _ => Self::Updates,
            },
            _ => Self::Unreadable,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Unreadable => crate::chrome::TRY_AGAIN,
            Self::Gone => "Locate file…",
            Self::Choose => "Choose a replay…",
            Self::Check => crate::update_entry::CHECK,
            Self::Download => "Download update",
            Self::Reopen => "Update and reopen",
            Self::Updates => "View updates",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Gone | Self::Choose => Icon::Folder,
            Self::Unreadable | Self::Check | Self::Download | Self::Reopen | Self::Updates => Icon::Refresh,
        }
    }

    pub fn act(self, role: Role) -> Act {
        match self {
            Self::Unreadable => Act::app(AppEvent::Campaign(role, CampaignEvent::Retry)),
            Self::Gone | Self::Choose => Act::PickRecording { replace_failed: Some(role) },
            Self::Check => Act::app(AppEvent::Update(app_state::update::UpdateEvent::Check)),
            Self::Download => Act::app(AppEvent::Update(app_state::update::UpdateEvent::Download)),
            Self::Reopen => Act::UpdateAndReopen(role),
            Self::Updates => Act::app(AppEvent::Go(app_state::app::Location::Settings(app_state::app::Section::About))),
        }
    }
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
    pub pinned: Option<bool>,
}

pub fn actions(row: &Row, busy: bool) -> Vec<RowAction> {
    let mut out = Vec::new();
    if let (Some(failure), Some(_)) = (row.failed, row.role) {
        out.push(RowAction::Recover(failure));
        if failure == Failure::Gone {
            out.push(RowAction::Remove);
        }
    }
    if let Some(pinned) = row.pinned {
        out.push(RowAction::Pin(!pinned));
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

pub(crate) fn renaming_path(ctx: &egui::Context) -> Option<PathBuf> {
    ctx.data(|data| data.get_temp::<Renaming>(rename_id())).map(|renaming| renaming.row.path)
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
                (RowAction::Recover(failure), Some(role), _) => acts.push(failure.act(role)),
                (RowAction::Pin(pin), _, Some(recording)) => acts.push(Act::app(AppEvent::Note(app_state::session::NoteEdit::Pin(recording, row.path, pin)))),
                (RowAction::Rename, ..) => begin_rename(ctx, &row),
                (RowAction::ChangeFlag, _, Some(_)) => {
                    ctx.data_mut(|data| data.insert_temp(flag_popover_id(), (row, anchor)));
                    kit_ui::popover_open(ctx, flag_popover_id(), None);
                }
                (RowAction::ShownFlag, _, Some(recording)) => acts.push(Act::app(AppEvent::Edits(EditsEvent::Do(Job::Flag { recording, tag: None })))),
                (RowAction::Remove | RowAction::Unload, Some(role), _) => acts.push(Act::app(AppEvent::Campaign(role, CampaignEvent::Close))),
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
    let mut entries: Vec<_> = countries.iter().filter_map(|country| picker::country_entry(country, chosen == Some(country.tag.as_str()))).collect();
    entries.sort_by_key(|entry| !entry.selected);
    let config = kit_ui::PopoverConfig::new(id, anchor, CAMPAIGN_FLAG)
        .align(kit_ui::PopoverAlign::Start)
        .width(kit.c.country_menu_width)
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

pub use app_base::library_ops::{campaign_id, flags, recording_of, rename, run, set_flag};

#[cfg(test)]
mod tests {
    use super::*;

    const CAMPAIGN: &str = "00000000-0000-4000-8000-000000000000";

    fn row() -> Row {
        Row { path: PathBuf::from("Germany 1936.battleplan"), name: "Germany 1936".into(), recording: Some(recording_of(CAMPAIGN)), role: None, failed: None, opening: false, open: false, shown: false, flagged: false, pinned: None }
    }

    #[test]
    fn the_row_menu_offers_what_the_row_can_do() {
        use RowAction::*;
        assert_eq!(actions(&row(), false), [Rename], "a library row can be renamed");
        assert_eq!(actions(&Row { pinned: Some(false), ..row() }, false), [Pin(true), Rename]);
        assert_eq!(actions(&Row { pinned: Some(true), ..row() }, false), [Pin(false), Rename]);
        assert_eq!(actions(&Row { recording: None, ..row() }, false), [], "a file whose campaign was not read offers nothing");
        assert_eq!(actions(&row(), true), [], "nothing while another change runs");
        let open = Row { role: Some(Role(0)), open: true, ..row() };
        assert_eq!(actions(&open, false), [Rename, Unload], "an open campaign that is not shown cannot list its countries for a flag");
        assert_eq!(actions(&Row { shown: true, ..open.clone() }, false), [Rename, ChangeFlag, Unload]);
        assert_eq!(actions(&Row { shown: true, flagged: true, ..open }, false), [Rename, ChangeFlag, ShownFlag, Unload], "the shown country's flag is offered only while a flag is chosen");
        assert_eq!(actions(&Row { role: Some(Role(1)), failed: Some(Failure::Unreadable), ..row() }, false), [Recover(Failure::Unreadable), Rename], "a campaign that failed to open can be tried again");
        assert_eq!(actions(&Row { role: Some(Role(1)), failed: Some(Failure::Gone), ..row() }, false), [Recover(Failure::Gone), Remove]);
        for failure in [Failure::Unreadable, Failure::Gone, Failure::Choose, Failure::Check, Failure::Download, Failure::Reopen, Failure::Updates] {
            let shown = crate::chrome::open_failure("why", failure);
            assert_eq!(shown.action, Some(Recover(failure).item().label));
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
        assert_eq!(renaming_path(&ctx).as_ref(), Some(&path));
        frame(Vec::new());
        frame(Vec::new());
        let acts = frame(vec![egui::Event::Text("Plan Z".into()), key(egui::Key::Enter)]);
        assert_eq!(acts, [Act::app(AppEvent::Edits(EditsEvent::Do(Job::Rename { recording: recording_of(CAMPAIGN), path, name: "Plan Z".into() })))], "Enter saves the typed name over the old one");
        assert!(renaming_path(&ctx).is_none(), "and the row returns");
        begin_rename(&ctx, &row());
        frame(Vec::new());
        frame(Vec::new());
        assert_eq!(frame(vec![egui::Event::Text("Thrown away".into()), key(egui::Key::Escape)]), [], "Escape keeps the old name");
        assert!(renaming_path(&ctx).is_none());
        begin_rename(&ctx, &row());
        frame(Vec::new());
        frame(Vec::new());
        assert_eq!(frame(vec![key(egui::Key::Enter)]), [], "the same name is not a rename");
    }

}

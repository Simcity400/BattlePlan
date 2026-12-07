use std::path::{Path, PathBuf};

use app_state::app::{App, AppEvent};
use app_state::library::{EditsEvent, Finished, Flags, Job, Task};
use app_state::session::{CampaignEvent, RecordingId, Role};
use egui::{Id, Ui};
use replay_files::recording_files::{self, NamesLock};
use replay_settings::recorder_settings::RecorderSettings;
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
pub const FLAGS: &str = "Campaign Flags";
pub const NAME_REFUSED: &str = "Choose a name with a letter or number Windows allows in file names.";
pub const NOT_A_RECORDING: &str = "Choose a BattlePlan recording to rename.";
pub const RECORDER_SAVING: &str = "BattlePlan Recorder is saving into this folder. Try again in a moment.";
pub const RECORDER_WRITING: &str = "BattlePlan Recorder is recording into this file. Rename it once the session is saved.";
pub const NOT_A_CAMPAIGN: &str = "This recording names no campaign, so its flag can’t be kept.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    TryAgain,
    Rename,
    ChangeFlag,
    ShownFlag,
    Unload,
}

impl RowAction {
    fn item(self) -> MenuItem<'static> {
        match self {
            RowAction::TryAgain => MenuItem::new(crate::chrome::TRY_AGAIN).icon(Icon::Refresh),
            RowAction::Rename => MenuItem::new(RENAME).icon(Icon::Edit).hint("F2"),
            RowAction::ChangeFlag => MenuItem::new(CHANGE_FLAG).icon(Icon::Flag),
            RowAction::ShownFlag => MenuItem::new(SHOWN_FLAG).icon(Icon::Refresh),
            RowAction::Unload => MenuItem::new(UNLOAD).icon(Icon::Close).ruled(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub path: PathBuf,
    pub name: String,
    pub recording: Option<RecordingId>,
    pub role: Option<Role>,
    pub failed: bool,
    pub opening: bool,
    pub open: bool,
    pub shown: bool,
    pub flagged: bool,
}

pub fn actions(row: &Row, busy: bool) -> Vec<RowAction> {
    let mut out = Vec::new();
    if row.failed && row.role.is_some() {
        out.push(RowAction::TryAgain);
    }
    if !row.opening && !busy && row.recording.is_some() {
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
                (RowAction::TryAgain, Some(role), _) => acts.push(Act::app(AppEvent::Campaign(role, CampaignEvent::Retry))),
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
        .padding(egui::Vec2::splat(kit.c.picker_pad))
        .opener(kit_ui::popover_opener(ctx, id));
    let out = crate::menu::popover(ctx, kit, config, |m| {
        let c = m.kit.c;
        m.boxed(taffy::Style { padding: crate::menu::build::pad(c.picker_row_pad_x, c.menu_row_pad_y), ..crate::menu::build::row(0.0) }, |m| m.group(CAMPAIGN_FLAG));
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
                empty_message: "No countries at this date.",
                no_match: &|query| format!("{query} isn’t in this recording at this date."),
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
        ui.add_space(c.popover_compact_pad);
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

fn campaign_id(recording: &RecordingId) -> Option<String> {
    let hex = recording.0.as_bytes();
    if hex.is_empty() || hex.len() % 2 != 0 {
        return None;
    }
    let bytes: Option<Vec<u8>> = hex.chunks(2).map(|pair| std::str::from_utf8(pair).ok().and_then(|pair| u8::from_str_radix(pair, 16).ok())).collect();
    bytes.and_then(|bytes| String::from_utf8(bytes).ok())
}

fn recording_of(campaign: &str) -> RecordingId {
    RecordingId(campaign.bytes().map(|byte| format!("{byte:02x}")).collect())
}

pub fn run(job: &Job, settings: &Path) -> Result<Finished, String> {
    match job {
        Job::Rename { recording, path, name } => rename(path, name, recording, settings).map(|(_, warning)| Finished { warning, flags: None }),
        Job::Flag { recording, tag } => set_flag(recording, tag.as_deref(), settings).map(|(flags, warning)| Finished { warning, flags: Some(flags) }),
    }
}

pub fn flags(settings: &Path) -> Result<Flags, String> {
    let settings = RecorderSettings::load_from(settings).map_err(|error| format!("The recorder’s settings couldn’t be read: {error}"))?;
    Ok(held_flags(&settings))
}

fn held_flags(settings: &RecorderSettings) -> Flags {
    settings.campaigns.iter().filter_map(|(campaign, choice)| choice.flag.clone().map(|flag| (recording_of(campaign), flag))).collect()
}

pub fn set_flag(recording: &RecordingId, tag: Option<&str>, settings: &Path) -> Result<(Flags, Option<String>), String> {
    let campaign = campaign_id(recording).ok_or(NOT_A_CAMPAIGN)?;
    let tag = tag.map(str::trim).filter(|tag| !tag.is_empty() && !tag.contains('\0')).map(str::to_owned);
    let applied = RecorderSettings::update_at(settings, |settings| settings.campaigns.entry(campaign).or_default().flag = tag).map_err(|error| format!("The campaign flag couldn’t be saved: {error}"))?;
    let warning = applied.warning.map(|warning| format!("The flag was changed, but Windows didn’t confirm it was saved: {warning}"));
    Ok((held_flags(&applied.value), warning))
}

pub fn rename(path: &Path, name: &str, recording: &RecordingId, settings: &Path) -> Result<(PathBuf, Option<String>), String> {
    let failed = |error: std::io::Error| format!("The recording couldn’t be renamed: {error}");
    let stem = recording_files::file_stem(name).ok_or(NAME_REFUSED)?;
    if !path.is_file() || !recording_files::is_recording(path) {
        return Err(NOT_A_RECORDING.into());
    }
    let folder = std::fs::canonicalize(path.parent().ok_or(NOT_A_RECORDING)?).map_err(failed)?;
    let _lock = NamesLock::try_now(&folder).map_err(failed)?.ok_or(RECORDER_SAVING)?;
    let campaign = campaign_id(recording);
    let (renamed, warning) = RecorderSettings::hold_at(settings, |held| {
        let mut added = false;
        let mut warning = None;
        if let Some(campaign) = &campaign {
            warning = held
                .update(|settings| {
                    added = !settings.name_chosen(&folder, campaign.as_bytes());
                    settings.choose_name(&folder, campaign, true);
                })?
                .warning;
        }
        let renamed = recording_files::rename(path, &stem);
        if renamed.is_err()
            && let (true, Some(campaign)) = (added, &campaign)
        {
            warning = held.update(|settings| settings.choose_name(&folder, campaign, false))?.warning.or(warning);
        }
        Ok((renamed, warning))
    })
    .map_err(failed)?;
    let warning = warning.map(|warning| format!("The recording was renamed, but BattlePlan Recorder may not keep the name: {warning}"));
    renamed.map(|renamed| (renamed, warning)).map_err(|error| if error.raw_os_error() == Some(32) { RECORDER_WRITING.to_owned() } else { failed(error) })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAMPAIGN: &str = "00000000-0000-4000-8000-000000000000";

    fn home(name: &str) -> PathBuf {
        let at = std::env::temp_dir().join("battleplan-library-controls").join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).unwrap();
        at
    }

    #[test]
    fn a_rename_moves_the_file_and_marks_the_name_chosen() {
        let home = home("rename");
        let folder = home.join("recordings");
        std::fs::create_dir_all(&folder).unwrap();
        let settings = home.join("recorder").join("settings.json");
        let from = folder.join("Germany 1936.battleplan");
        std::fs::write(&from, b"a test's own bytes").unwrap();
        let recording = recording_of(CAMPAIGN);
        assert_eq!(campaign_id(&recording).as_deref(), Some(CAMPAIGN), "the app's recording id is the recorder's campaign key in hex");
        assert_eq!(rename(&from, "  ", &recording, &settings), Err(NAME_REFUSED.into()), "a name with nothing a file name allows is refused by name");
        let (to, warning) = rename(&from, "Plan: Z?", &recording, &settings).unwrap();
        assert_eq!(warning, None);
        assert_eq!(to, folder.join("Plan Z.battleplan"), "characters a file name refuses become spaces, collapsed");
        assert!(!from.exists() && std::fs::read(&to).unwrap() == b"a test's own bytes", "the file moved whole");
        let chosen = RecorderSettings::load_from(&settings).unwrap();
        assert!(chosen.name_chosen(&std::fs::canonicalize(&folder).unwrap(), CAMPAIGN.as_bytes()), "the recorder keeps the name the user chose");
        assert_eq!(rename(&from, "Again", &recording, &settings), Err(NOT_A_RECORDING.into()), "a file no longer there is not renamed");
        let _ = std::fs::remove_dir_all(&home);
    }

    fn row() -> Row {
        Row { path: PathBuf::from("Germany 1936.battleplan"), name: "Germany 1936".into(), recording: Some(recording_of(CAMPAIGN)), role: None, failed: false, opening: false, open: false, shown: false, flagged: false }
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
        assert_eq!(actions(&Row { role: Some(Role(1)), failed: true, ..row() }, false), [TryAgain, Rename], "a campaign that failed to open can be tried again");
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

    #[test]
    fn a_flag_is_kept_in_the_recorders_settings_and_cleared_again() {
        let home = home("flag");
        let settings = home.join("recorder").join("settings.json");
        let recording = recording_of(CAMPAIGN);
        assert_eq!(flags(&settings).unwrap(), Flags::new(), "no settings file holds no flags");
        let (held, warning) = set_flag(&recording, Some("GER"), &settings).unwrap();
        assert_eq!((held.get(&recording).map(String::as_str), warning), (Some("GER"), None));
        assert_eq!(RecorderSettings::load_from(&settings).unwrap().campaigns[CAMPAIGN].flag.as_deref(), Some("GER"), "stored where the old app stored it");
        assert_eq!(flags(&settings).unwrap(), held, "and read back from there");
        let (held, _) = set_flag(&recording, None, &settings).unwrap();
        assert!(held.is_empty() && !RecorderSettings::load_from(&settings).unwrap().campaigns.contains_key(CAMPAIGN), "the shown country's flag again: nothing is kept");
        assert_eq!(set_flag(&RecordingId("zz".into()), Some("GER"), &settings), Err(NOT_A_CAMPAIGN.into()));
        std::fs::write(&settings, b"not json").unwrap();
        let failed = run(&Job::Flag { recording, tag: Some("ENG".into()) }, &settings).unwrap_err();
        assert!(failed.starts_with("The campaign flag couldn’t be saved:"), "a settings file that can't be read is a named failure: {failed}");
        let _ = std::fs::remove_dir_all(&home);
    }
}

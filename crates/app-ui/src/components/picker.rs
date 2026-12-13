use std::borrow::Cow;
use std::sync::Arc;

use egui::{Id, Response, Vec2, WidgetInfo, WidgetType};
use scene_style::TypeRole;
use taffy::prelude::*;
use widget_core::art::Art;

use crate::components::{self as kit_ui, Kit};
use crate::icons::Icon;
use crate::menu::build;
use crate::menu::Menu;

const COUNTRIES_STATUS_KEY: &str = "battleplan picker countries status";
const HEADER_FLAG_KEY: &str = "battleplan header flag size";

#[derive(Clone)]
pub struct PickerEntry<'a> {
    pub key: &'a str,
    pub name: Option<&'a str>,
    pub name_missing: Option<&'a str>,
    pub tag: Option<&'a str>,
    pub accessible: Cow<'a, str>,
    pub search: String,
    pub art: Option<&'a Arc<str>>,
    pub leading_icon: Option<Icon>,
    pub note: Option<&'a str>,
    pub selected: bool,
    pub is_unset: bool,
    pub ruled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickerAction {
    Unset,
    Choose(String),
    Retry,
    Details(String),
}

pub const NO_MATCHING_COUNTRIES: &str = "No Matching Countries";
pub const NO_MATCHING_CHOICES: &str = "No Matching Choices";
pub const NOT_AT_THIS_DATE: &str = "Not At This Date";
pub const COUNTRIES_UNAVAILABLE: &str = "Countries Unavailable";

pub fn chosen_count(count: usize) -> String {
    format!("{count} Chosen")
}

pub struct PickerConfig<'a> {
    pub id: Id,
    pub search_label: &'a str,
    pub search_placeholder: &'a str,
    pub max_height: f32,
    pub multi: bool,
    pub loading: bool,
    pub error: Option<&'a str>,
    pub empty_message: &'a str,
    pub no_match: &'a str,
    pub gone: &'a [String],
    pub autofocus_search: bool,
    pub retry: bool,
    pub head: Option<&'a str>,
}

pub struct ChosenCountry<'a> {
    pub tag: &'a str,
    pub name: Option<&'a str>,
    pub subtitle: Option<&'a str>,
    pub art: Option<&'a Arc<str>>,
    pub present: bool,
}

#[derive(Clone, Debug, Default)]
struct PickerSession {
    query: String,
    active: Option<usize>,
    list_focused: bool,
    scroll_top: f32,
    scroll_target: Option<f32>,
    reveal_selected: bool,
    last_frame: u64,
}

#[derive(Clone, Debug, Default)]
struct CountriesStatus {
    pending: bool,
    error: Option<String>,
}

pub fn header_flag_size(ctx: &egui::Context, kit: &Kit) -> Vec2 {
    ctx.data(|data| data.get_temp::<Vec2>(Id::new(HEADER_FLAG_KEY))).unwrap_or(Vec2::new(kit.c.header_flag_width, kit.c.header_flag_height))
}

pub fn store_countries_status(ctx: &egui::Context, pending: bool, error: Option<String>) {
    ctx.data_mut(|data| data.insert_temp(Id::new(COUNTRIES_STATUS_KEY), CountriesStatus { pending, error }));
}

pub fn countries_status(ctx: &egui::Context) -> (bool, Option<String>) {
    ctx.data(|data| data.get_temp::<CountriesStatus>(Id::new(COUNTRIES_STATUS_KEY)).map_or((false, None), |status| (status.pending, status.error)))
}

pub fn move_index(key: egui::Key, current: Option<usize>, count: usize, page: usize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    match key {
        egui::Key::ArrowDown => Some(match current {
            Some(at) => (at + 1) % count,
            None => 0,
        }),
        egui::Key::ArrowUp => Some(match current {
            Some(at) => (at + count - 1) % count,
            None => count - 1,
        }),
        egui::Key::Home => Some(0),
        egui::Key::End => Some(count - 1),
        egui::Key::PageDown => Some(current.map_or(0, |at| (at + page.max(1)).min(count - 1))),
        egui::Key::PageUp => Some(current.map_or(0, |at| at.saturating_sub(page.max(1)))),
        _ => None,
    }
}

pub fn reveal_scroll(index: usize, scroll_top: f32, viewport_height: f32, row_height: f32) -> f32 {
    let top = index as f32 * row_height;
    let bottom = top + row_height;
    if top < scroll_top {
        top
    } else if bottom > scroll_top + viewport_height {
        (bottom - viewport_height).max(0.0)
    } else {
        scroll_top
    }
}

pub fn flag_art(handle: Option<&Arc<str>>, tag: &str) -> Art {
    match handle {
        Some(handle) => Art::new(Arc::clone(handle), tag),
        None => Art::missing(tag, crate::header::NO_FLAG),
    }
}

fn row_id(picker: Id, key: &str) -> Id {
    Id::new(("picker row", picker, key))
}

fn search_row(m: &mut Menu<'_>, query: &mut String, placeholder: &str, label: &str, id: Id) -> (Response, bool) {
    let c = m.kit.c;
    let mut cleared = false;
    let mut field = None;
    m.boxed(Style { padding: taffy::Rect { left: length(c.picker_search_inset), right: length(c.picker_search_inset), top: length(c.picker_search_inset), bottom: length(c.picker_search_margin_bottom) }, ..build::column(0.0) }, |m| {
        let search = m.search(id, query, label, placeholder, None);
        cleared = search.cleared;
        field = Some(search.field);
    });
    (field.expect("the search row holds its field"), cleared)
}

fn picker_row(m: &mut Menu<'_>, picker: Id, entry: &PickerEntry<'_>, active: bool, sole: bool) -> Response {
    let c = m.kit.c;
    let id = row_id(picker, entry.key);
    let style = match entry.note {
        Some(_) => Style { min_size: Size { width: auto(), height: length(m.kit.menu.picker_row_height) }, padding: build::pad(c.picker_row_pad_x, m.kit.menu.pad_y), ..build::row(c.picker_row_gap) },
        None => Style { size: Size { width: auto(), height: length(m.kit.menu.picker_row_height) }, padding: build::pad(c.picker_row_pad_x, 0.0), ..build::row(c.picker_row_gap) },
    };
    let state = crate::menu::build::RowState { selected: entry.selected, check: true, ..Default::default() };
    let mut cut = false;
    let (response, ()) = m.menu_row(id, &state, style, |m, response| {
        cut = response.rect.width() > 0.0 && row_width(m, entry) > response.rect.width() + 0.5;
        let highlighted = response.hovered() || response.has_focus() || active || sole;
        if entry.tag.is_some() || entry.art.is_some() {
            let art = flag_art(entry.art, entry.tag.unwrap_or(entry.key));
            m.flag(art, c.picker_row_flag_width, c.picker_row_flag_height);
        } else if let Some(icon) = entry.leading_icon {
            m.boxed(Style { size: build::sq(c.picker_row_flag_width, c.picker_row_flag_height), align_items: AlignItems::CENTER, justify_content: JustifyContent::CENTER, flex_shrink: 0.0, ..Default::default() }, |m| {
                m.icon(icon, c.picker_icon_size, if entry.selected || highlighted { c.overlay_ink } else { c.overlay_quiet_ink }, false);
            });
        }
        match entry.name {
            Some(name) if entry.tag.is_none() && entry.name_missing.is_some() => {
                if let Some(why) = entry.name_missing {
                    crate::missing::met("Choice Names", why, None);
                }
                m.label(name, TypeRole::Body, c.row_ink, true);
            }
            Some(name) => match entry.note {
                Some(note) => m.boxed(build::grow(build::column(0.0)), |m| {
                    m.label(name, TypeRole::Body, c.row_ink, false);
                    m.label(note, TypeRole::Label, c.overlay_quiet_ink, false);
                }),
                None => m.label(name, TypeRole::Body, c.row_ink, false),
            },
            None => {
                if let Some(why) = entry.name_missing {
                    crate::missing::met("Country Names", why, None);
                }
                m.label(entry.tag.unwrap_or(entry.key), TypeRole::BodyStrong, c.row_ink, false);
            }
        }
        if let (Some(_), Some(tag)) = (entry.name, entry.tag) {
            m.text(tag, TypeRole::LabelStrong, if entry.selected || highlighted { c.overlay_ink } else { c.overlay_quiet_ink });
        }
    });
    m.light(id, active || sole);
    let response = match entry.name {
        Some(name) if cut => kit_ui::on_hover_tooltip(response, &m.kit, name, false),
        _ => response,
    };
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::Button, true, entry.accessible.as_ref());
        info.selected = entry.selected.then_some(true);
        info
    });
    response
}

pub fn picker(m: &mut Menu<'_>, config: PickerConfig<'_>, entries: &[PickerEntry<'_>]) -> Option<PickerAction> {
    let c = m.kit.c;
    let ctx = m.ctx();
    let row_height = m.kit.menu.picker_row_height;
    let frame_nr = ctx.cumulative_frame_nr();
    let session_key = config.id.with("picker session");
    let search_id = config.id.with("search");
    let list_id = config.id.with("listbox");
    let mut state = ctx.data(|data| data.get_temp::<PickerSession>(session_key)).unwrap_or_default();
    let fresh = m.scope.just_opened || state.last_frame.saturating_add(1) < frame_nr;
    if fresh {
        state = PickerSession { query: String::new(), active: None, list_focused: false, scroll_top: 0.0, scroll_target: None, reveal_selected: !config.multi, last_frame: frame_nr };
    }
    state.last_frame = frame_nr;

    let before_query = state.query.clone();
    let (search, cleared) = search_row(m, &mut state.query, config.search_placeholder, config.search_label, search_id);
    if config.autofocus_search {
        m.scope.autofocus(&search);
    }
    if state.query != before_query || cleared {
        state.active = None;
        state.list_focused = false;
        state.scroll_target = Some(0.0);
        state.reveal_selected = false;
    }

    let needle = state.query.trim().to_lowercase();
    let filtered: Vec<&PickerEntry<'_>> = if needle.is_empty() { entries.iter().collect() } else { entries.iter().filter(|entry| !entry.is_unset && entry.search.contains(&needle)).collect() };
    let ruled = filtered.iter().take_while(|entry| entry.is_unset).any(|entry| entry.ruled);
    let lead = if config.head.is_some() || ruled { filtered.iter().take_while(|entry| entry.is_unset).count() } else { 0 };
    let listed = filtered.len() - lead;

    if state.reveal_selected && needle.is_empty() && !filtered.is_empty() {
        state.reveal_selected = false;
        if let Some(at) = filtered.iter().position(|entry| entry.selected) {
            let offset = (at.saturating_sub(lead) as f32 * row_height - f32::midpoint(config.max_height - row_height, 0.0)).max(0.0);
            state.scroll_target = Some(offset);
        }
    }
    if let Some(at) = state.active
        && at >= filtered.len()
    {
        state.active = (!filtered.is_empty()).then_some(filtered.len() - 1);
    }

    let sole = (!needle.is_empty() && filtered.len() == 1).then_some(0);
    let search_focused = ctx.memory(|memory| memory.has_focus(search_id));
    let search_entered = search.lost_focus() && ctx.input(|input| input.key_pressed(egui::Key::Enter));
    let mut picked = None;
    let action_of = |entry: &PickerEntry<'_>| if entry.key == UNSET { PickerAction::Unset } else { PickerAction::Choose(entry.key.to_owned()) };
    let reveal = |state: &mut PickerSession, at: usize| {
        if at >= lead {
            state.scroll_target = Some(reveal_scroll(at - lead, state.scroll_top, config.max_height, row_height));
        }
    };

    if search_entered
        && let Some(idx) = sole
    {
        picked = Some(action_of(filtered[idx]));
    } else if search_focused {
        state.list_focused = false;
        ctx.memory_mut(|memory| memory.set_focus_lock_filter(search_id, egui::EventFilter { vertical_arrows: true, ..Default::default() }));
        if !filtered.is_empty() && ctx.input(|input| input.key_pressed(egui::Key::ArrowDown)) {
            state.list_focused = true;
            state.active = Some(0);
            reveal(&mut state, 0);
            let first = row_id(config.id, filtered[0].key);
            ctx.memory_mut(|memory| {
                memory.request_focus(first);
                memory.move_focus(egui::FocusDirection::None);
            });
        } else if let Some(idx) = sole
            && ctx.input(|input| input.key_pressed(egui::Key::Enter))
        {
            picked = Some(action_of(filtered[idx]));
        }
    } else if !filtered.is_empty() {
        let focused = ctx.memory(|memory| memory.focused());
        if let Some(idx) = focused.and_then(|id| filtered.iter().position(|entry| row_id(config.id, entry.key) == id)) {
            state.list_focused = true;
            state.active = Some(idx);
        }
        if state.list_focused {
            if let Some(id) = focused {
                ctx.memory_mut(|memory| memory.set_focus_lock_filter(id, egui::EventFilter { vertical_arrows: true, ..Default::default() }));
            }
            let page = (config.max_height / row_height).floor().max(1.0) as usize;
            let key = ctx.input(|input| [egui::Key::ArrowDown, egui::Key::ArrowUp, egui::Key::Home, egui::Key::End, egui::Key::PageDown, egui::Key::PageUp].into_iter().find(|&key| input.key_pressed(key)));
            if let Some(key) = key
                && let Some(next) = move_index(key, state.active, filtered.len(), page)
            {
                state.active = Some(next);
                reveal(&mut state, next);
                let id = row_id(config.id, filtered[next].key);
                ctx.memory_mut(|memory| {
                    memory.request_focus(id);
                    memory.move_focus(egui::FocusDirection::None);
                });
            } else if ctx.input(|input| input.key_pressed(egui::Key::Enter) || input.key_pressed(egui::Key::Space))
                && let Some(at) = state.active.filter(|&at| at < filtered.len())
            {
                picked = Some(action_of(filtered[at]));
            }
        }
    }

    if !config.gone.is_empty() {
        let count = chosen_count(config.gone.len());
        let names = crate::chrome::shown_names(config.gone, c.recording_details_names_count as usize).join(", ");
        m.status(config.id.with("gone"), &kit_ui::Status::new(kit_ui::StatusTone::Warning, NOT_AT_THIS_DATE).quantity(&count).reason(&names));
    }
    if let Some(why) = config.error {
        let shown = chrome_controls::status::failure(COUNTRIES_UNAVAILABLE, if config.retry { crate::chrome::TRY_AGAIN } else { "" }, why);
        match m.status(config.id.with("error"), &shown) {
            Some(kit_ui::Press::Action) => picked = Some(PickerAction::Retry),
            Some(kit_ui::Press::Details | kit_ui::Press::Copy) => picked = Some(PickerAction::Details(why.to_owned())),
            None => {}
        }
    }
    let quiet = |m: &mut Menu<'_>, shown: &kit_ui::Status<'_>| {
        m.boxed(Style { padding: build::pad(c.picker_row_pad_x, c.picker_empty_pad_y), justify_content: JustifyContent::CENTER, ..build::row(0.0) }, |m| m.status(config.id.with("empty"), shown));
    };
    if config.loading {
        quiet(m, &kit_ui::Status::new(kit_ui::StatusTone::Busy, crate::header::LOADING_COUNTRIES));
    } else if filtered.is_empty() && config.error.is_none() {
        quiet(m, &kit_ui::Status::new(kit_ui::StatusTone::Quiet, if state.query.trim().is_empty() { config.empty_message } else { config.no_match }));
    } else if !filtered.is_empty() {
        m.column(0.0, |m| {
            for (idx, entry) in filtered.iter().enumerate().take(lead) {
                if picker_row(m, config.id, entry, state.list_focused && state.active == Some(idx), !state.list_focused && sole == Some(idx)).clicked() {
                    picked = Some(action_of(entry));
                }
                if entry.ruled {
                    m.separator();
                }
            }
            if ruled && config.head.is_none() && lead < filtered.len() {
                m.separator();
            }
            if let Some(head) = config.head {
                m.space(c.menu_separator_pad_y);
                let head = if needle.is_empty() { head.to_owned() } else { format!("{head} · {listed}") };
                m.boxed(Style { padding: build::pad(c.picker_row_pad_x, 0.0), ..build::row(0.0) }, |m| m.group(&head));
            }
            if let Some(target) = state.scroll_target.take() {
                build::set_offset(&ctx, list_id, target.max(0.0));
            }
            m.list(list_id, listed, row_height, config.max_height, |m, at| {
                let idx = at + lead;
                let entry = filtered[idx];
                if picker_row(m, config.id, entry, state.list_focused && state.active == Some(idx), !state.list_focused && sole == Some(idx)).clicked() {
                    picked = Some(action_of(entry));
                }
            });
        });
        state.scroll_top = build::offset_of(&ctx, list_id);
    }
    ctx.data_mut(|data| data.insert_temp(session_key, state));
    picked
}

fn row_width(m: &Menu<'_>, entry: &PickerEntry<'_>) -> f32 {
    let c = m.kit.c;
    let words = match (entry.name, entry.tag) {
        (Some(name), Some(tag)) => m.width(name, TypeRole::Body) + c.picker_row_gap + m.width(tag, TypeRole::LabelStrong),
        (Some(name), None) => m.width(name, TypeRole::Body).max(entry.note.map_or(0.0, |note| m.width(note, TypeRole::Label))),
        (None, tag) => m.width(tag.unwrap_or(entry.key), TypeRole::BodyStrong),
    };
    let lead = if entry.tag.is_some() || entry.art.is_some() || entry.leading_icon.is_some() { c.picker_row_flag_width + c.picker_row_gap } else { 0.0 };
    (c.picker_row_pad_x + lead + words + c.picker_row_gap + m.kit.menu.icon + c.picker_row_pad_x).ceil()
}

pub fn chosen_list(m: &mut Menu<'_>, salt: Id, chosen: &[ChosenCountry<'_>]) -> Option<String> {
    if chosen.is_empty() {
        return None;
    }
    let c = m.kit.c;
    let mut removed = None;
    m.column(c.menu_item_gap, |m| {
        for item in chosen {
            let shown = item.name.unwrap_or(item.tag);
            let style = Style { size: Size { width: auto(), height: length(c.picker_chosen_row_height) }, padding: build::pad(c.picker_chosen_pad_x, 0.0), ..build::row(c.picker_chosen_gap) };
            let state = crate::menu::build::RowState { availability: crate::components::Availability::Held(""), ..Default::default() };
            m.menu_row(Id::new(("chosen row", salt, item.tag)), &state, style, |m, _| {
                let art = if item.present { flag_art(item.art, item.tag) } else { Art::missing(item.tag, item.subtitle.unwrap_or_default()) };
                m.flag(art, c.picker_chosen_flag_width, c.picker_chosen_flag_height);
                m.boxed(build::grow(build::column(0.0)), |m| {
                    m.label(shown, TypeRole::Body, c.row_ink, false);
                    m.label(item.subtitle.unwrap_or(item.tag), TypeRole::Micro, c.overlay_quiet_ink, false);
                });
                let remove = m.icon_button_sized(Id::new(("chosen remove", salt, item.tag)), Icon::Close, &format!("{REMOVE} {shown}"), chrome_controls::metrics::IconButton { hit: c.picker_remove_size, glyph: c.popover_small_icon_size }, false, crate::components::Availability::Open);
                if remove.clicked() {
                    removed = Some(item.tag.to_owned());
                }
            });
        }
    });
    removed
}

pub const CLEAR_SEARCH: &str = "Clear Search";
pub const REMOVE: &str = "Remove";

pub fn country_entry(country: &crate::header::Country, selected: bool) -> Option<PickerEntry<'_>> {
    if !country.selectable {
        return None;
    }
    let name = country.display_name();
    let search = match name {
        Some(name) => format!("{} {}", name.to_lowercase(), country.tag.to_lowercase()),
        None => country.tag.to_lowercase(),
    };
    Some(PickerEntry {
        key: &country.tag,
        name,
        name_missing: country.name_missing.as_deref(),
        tag: Some(&country.tag),
        accessible: Cow::Owned(country.label()),
        search,
        art: country.art.as_ref(),
        leading_icon: None,
        note: None,
        selected,
        is_unset: false,
        ruled: false,
    })
}

const UNSET: &str = "__unset__";

pub fn unset_entry<'a>(label: &'a str, icon: Icon, selected: bool) -> PickerEntry<'a> {
    pinned_entry(UNSET, label, icon, selected)
}

pub fn pinned_entry<'a>(key: &'a str, label: &'a str, icon: Icon, selected: bool) -> PickerEntry<'a> {
    PickerEntry {
        key,
        name: Some(label),
        name_missing: None,
        tag: None,
        accessible: Cow::Borrowed(label),
        search: label.to_lowercase(),
        art: None,
        leading_icon: Some(icon),
        note: None,
        selected,
        is_unset: true,
        ruled: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};

    fn test_kit() -> Kit {
        let scale = Scale::new(1.0).unwrap();
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), scale);
        let styles = FamilyStyles::at(scale);
        Kit::new(&tokens, &styles, true)
    }

    #[test]
    fn keyboard_navigation_wraps_jumps_and_pages_and_reveals_rows() {
        assert_eq!(move_index(egui::Key::ArrowDown, None, 5, 9), Some(0));
        assert_eq!(move_index(egui::Key::ArrowDown, Some(4), 5, 9), Some(0));
        assert_eq!(move_index(egui::Key::ArrowUp, None, 5, 9), Some(4));
        assert_eq!(move_index(egui::Key::ArrowUp, Some(0), 5, 9), Some(4));
        assert_eq!(move_index(egui::Key::Home, Some(3), 5, 9), Some(0));
        assert_eq!(move_index(egui::Key::End, Some(1), 5, 9), Some(4));
        assert_eq!(move_index(egui::Key::PageDown, Some(2), 20, 9), Some(11));
        assert_eq!(move_index(egui::Key::PageDown, Some(15), 20, 9), Some(19));
        assert_eq!(move_index(egui::Key::PageUp, Some(5), 20, 9), Some(0));
        assert_eq!(move_index(egui::Key::ArrowDown, Some(0), 0, 9), None);

        let row_height = test_kit().menu.picker_row_height;
        assert_eq!(reveal_scroll(0, 100.0, 340.0, row_height), 0.0);
        assert_eq!(reveal_scroll(12, 0.0, 340.0, row_height), 12.0 * row_height + row_height - 340.0);
        assert_eq!(reveal_scroll(3, 0.0, 340.0, row_height), 0.0);
    }

    fn harness() -> (Kit, egui::Context) {
        let kit = test_kit().compact();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.set_fonts(crate::style::fonts());
        (kit, ctx)
    }

    fn config<'a>(id: Id, error: Option<&'a str>, retry: bool, max_height: f32) -> PickerConfig<'a> {
        PickerConfig {
            id,
            search_label: crate::header::FIND_COUNTRY,
            search_placeholder: crate::header::FIND_COUNTRY,
            max_height,
            multi: false,
            loading: false,
            error,
            empty_message: crate::popovers::NO_COUNTRIES_HERE,
            no_match: NO_MATCHING_COUNTRIES,
            gone: &[],
            autofocus_search: true,
            head: None,
            retry,
        }
    }

    fn shown(ctx: &egui::Context, kit: &Kit, pop: Id, events: Vec<egui::Event>, body: impl FnOnce(&mut Menu<'_>) -> Option<PickerAction>) -> (Option<PickerAction>, egui::FullOutput) {
        let mut chosen = None;
        let mut body = Some(body);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800.0, 600.0));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
            let anchor = kit_ui::AnchorRect::of(egui::Rect::from_min_size(egui::pos2(16.0, 16.0), Vec2::new(120.0, 32.0)));
            let config = kit_ui::PopoverConfig::new(pop, anchor, "Choose Country").width(kit.c.country_menu_width);
            if let Some(body) = body.take() {
                let _ = crate::menu::popover(ui.ctx(), kit, config, |m| chosen = body(m));
            }
        });
        out.textures_delta.clear();
        (chosen, out)
    }

    #[test]
    fn a_failed_country_read_offers_try_again_and_reports_it() {
        let (kit, ctx) = harness();
        let entries = [];
        let why = "Couldn’t read the recording’s countries: the file is busy";
        let pop = Id::new("failed picker");
        let run = |events: Vec<egui::Event>, retry: bool| {
            let (chosen, out) = shown(&ctx, &kit, pop, events, |m| picker(m, config(pop.with("body"), Some(why), retry, kit.c.picker_list_max_height), &entries));
            let nodes: Vec<(String, egui::accesskit::Rect)> = out.platform_output.accesskit_update.map(|update| update.nodes.iter().filter_map(|(_, node)| Some((node.label().or(node.value())?.to_owned(), node.bounds()?))).collect()).unwrap_or_default();
            (chosen, nodes, crate::menu::sheets(&ctx))
        };
        run(Vec::new(), false);
        let (_, quiet, sheets) = run(Vec::new(), false);
        let said = |text: &str| sheets.iter().flat_map(|sheet| sheet.laid.items.iter()).any(|placed| matches!(&placed.kind, crate::menu::Kind::Text { text: shown, .. } if shown == text));
        assert!(said(COUNTRIES_UNAVAILABLE) && !said(why), "the failure is named, and its cause stays behind Details");
        assert!(!quiet.iter().any(|(label, _)| label == crate::chrome::TRY_AGAIN), "a picker that cannot retry offers no Try again");
        let (_, details) = quiet.iter().find(|(label, _)| label == chrome_controls::status::DETAILS).expect("the failed read offers Details");
        let at = egui::pos2(((details.x0 + details.x1) / 2.0) as f32, ((details.y0 + details.y1) / 2.0) as f32);
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        run(vec![egui::Event::PointerMoved(at), press(true)], false);
        let (chosen, ..) = run(vec![press(false)], false);
        assert_eq!(chosen, Some(PickerAction::Details(why.to_owned())), "Details hands the cause to the copyable failure details");
        run(Vec::new(), true);
        let (_, shown_nodes, _) = run(Vec::new(), true);
        let (_, bounds) = shown_nodes.iter().find(|(label, _)| label == crate::chrome::TRY_AGAIN).expect("the failed read offers Try again");
        let at = egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32);
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        run(vec![egui::Event::PointerMoved(at), press(true)], true);
        let (chosen, ..) = run(vec![press(false)], true);
        assert_eq!(chosen, Some(PickerAction::Retry), "Try again asks for the countries again");
    }

    #[test]
    fn chosen_countries_missing_at_this_date_are_one_counted_status_and_a_search_with_no_match_is_named() {
        let (kit, ctx) = harness();
        let entries = [];
        let gone = ["SPR".to_owned(), "GER".to_owned()];
        let pop = Id::new("stale picker");
        shown(&ctx, &kit, pop, Vec::new(), |m| picker(m, PickerConfig { gone: &gone, ..config(pop.with("body"), None, false, kit.c.picker_list_max_height) }, &entries));
        shown(&ctx, &kit, pop, Vec::new(), |m| picker(m, PickerConfig { gone: &gone, ..config(pop.with("body"), None, false, kit.c.picker_list_max_height) }, &entries));
        let texts: Vec<String> = crate::menu::sheets(&ctx).iter().flat_map(|sheet| sheet.laid.items.iter()).filter_map(|placed| match &placed.kind {
            crate::menu::Kind::Text { text, .. } => Some(text.clone()),
            _ => None,
        }).collect();
        assert!(texts.contains(&NOT_AT_THIS_DATE.to_owned()) && texts.contains(&chosen_count(2)), "{texts:?}");
        assert!(!texts.iter().any(|text| text.contains("SPR") || text.contains("isn’t")), "the tags are its reason, on hover, never a sentence per country: {texts:?}");
    }

    #[test]
    fn picker_search_sole_match_and_arrow_down_choose_by_keyboard() {
        let (kit, ctx) = harness();
        let countries = [
            crate::header::Country { selectable: true, tag: "ZZB".into(), slot: 1, name: Some("Bexmark".into()), name_missing: None, art: None },
            crate::header::Country { selectable: true, tag: "ZZA".into(), slot: 2, name: Some("Zedland".into()), name_missing: None, art: None },
        ];
        let entries: Vec<PickerEntry<'_>> = countries.iter().filter_map(|country| country_entry(country, country.slot == 2)).collect();
        let pop = Id::new("test_picker_pop");
        let run_in = |pop: Id, events: Vec<egui::Event>| shown(&ctx, &kit, pop, events, |m| picker(m, config(pop.with("body"), None, false, kit.c.picker_list_max_height), &entries)).0;
        let run = |events: Vec<egui::Event>| run_in(pop, events);
        let key = |key: egui::Key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        assert_eq!(run(Vec::new()), None);
        assert_eq!(run(Vec::new()), None);
        assert_eq!(run(vec![egui::Event::Text("Ze".into())]), None);
        assert_eq!(run(vec![key(egui::Key::Enter)]), Some(PickerAction::Choose("ZZA".into())), "Enter in the search picks the sole match");
        let walk = Id::new("test_picker_walk");
        run_in(walk, Vec::new());
        run_in(walk, Vec::new());
        run_in(walk, vec![key(egui::Key::ArrowDown)]);
        run_in(walk, Vec::new());
        assert_eq!(run_in(walk, vec![key(egui::Key::Enter)]), Some(PickerAction::Choose("ZZB".into())), "arrow down walks from the search into the list and Enter picks the row it reached"); 
    }

    #[test]
    fn picker_virtualizes_1500_countries_names_missing_art_and_cuts_a_long_name_instead_of_widening() {
        let (kit, ctx) = harness();
        let long = "Federal Republic of Kabardins and Karachay-Balkars";
        let named = |i: usize| match i {
            0 => None,
            3 => Some(long.to_owned()),
            i => Some(format!("Country {i:04}")),
        };
        let countries: Vec<crate::header::Country> = (0..1_500)
            .map(|i| crate::header::Country { selectable: true, tag: format!("Z{i:02}"), slot: i as u32, name: named(i), name_missing: (i == 0).then(|| "No recorded name".into()), art: (i > 0).then(|| Arc::from(format!("flag-chain/1/Z{i:02}"))) })
            .collect();
        let entries: Vec<PickerEntry<'_>> = countries.iter().filter_map(|c| country_entry(c, false)).collect();
        let pop = Id::new("big_picker");
        let run = || shown(&ctx, &kit, pop, Vec::new(), |m| picker(m, config(pop.with("body"), None, false, kit.c.picker_list_max_height), &entries));
        run();
        run();
        let sheets = crate::menu::sheets(&ctx);
        let items: Vec<&crate::menu::Placed> = sheets.iter().flat_map(|sheet| sheet.laid.items.iter()).collect();
        let rows = items.iter().filter(|placed| matches!(placed.kind, crate::menu::Kind::Hit { look: crate::menu::Look::Row { .. }, .. })).count();
        let shown_rows = (kit.c.picker_list_max_height / kit.menu.picker_row_height).ceil() as usize;
        assert!(rows > 0 && rows <= shown_rows + 2, "only the rows in view are laid out: {rows} of 1500");
        let arts: Vec<&Art> = items
            .iter()
            .filter_map(|placed| match &placed.kind {
                crate::menu::Kind::Art { art, .. } => Some(art),
                _ => None,
            })
            .collect();
        assert_eq!(arts.first().and_then(|art| art.why_missing()), Some(crate::header::NO_FLAG), "the first flag names why it is missing");
        assert!(arts[1..].iter().all(|art| art.why_missing().is_none()), "the others ask for their flags");
        let texts: Vec<&str> = items
            .iter()
            .filter_map(|placed| match &placed.kind {
                crate::menu::Kind::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(texts.contains(&"Z00") && !texts.iter().any(|text| text.contains("not recorded")), "an unnamed country row shows its tag and no note");
        let sheet = sheets.iter().find(|sheet| sheet.laid.items.iter().any(|placed| matches!(&placed.kind, crate::menu::Kind::Text { text, .. } if text == long))).expect("the long name is in sight");
        let cut = sheet.laid.items.iter().find_map(|placed| match &placed.kind {
            crate::menu::Kind::Text { text, .. } if text == long => Some(placed.rect),
            _ => None,
        });
        let whole = crate::menu::measure(&ctx).width(long, &kit.tokens.type_scale.get(TypeRole::Body));
        assert!(cut.is_some_and(|cut| cut.width() < whole && cut.x1 <= sheet.laid.size.0), "the long name is cut inside the menu's width rather than widening it: {cut:?} of {whole} in {}", sheet.laid.size.0);
    }
}

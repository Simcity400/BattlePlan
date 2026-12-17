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
    pub swatch: Option<widget_core::Paint>,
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
    Details(Box<crate::chrome::FailureDetail>),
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
    let (response, ()) = m.menu_row(id, &state, style, |m, response| {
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
        if let Some(paint) = entry.swatch {
            m.swatch(paint.into(), c.picker_icon_size, m.kit.tokens.radius.get(c.control_radius));
        }
    });
    m.light(id, active || sole);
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
        state = PickerSession { reveal_selected: !config.multi, ..PickerSession::default() };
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
            Some(kit_ui::Press::Details | kit_ui::Press::Copy) => picked = crate::chrome::FailureDetail::of(&shown).map(|detail| PickerAction::Details(Box::new(detail))),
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
        m.boxed(Style { max_size: Size { width: length(c.country_menu_width), height: auto() }, ..build::column(0.0) }, |m| {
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
    country.selectable.then(|| displayed_country(country, selected))
}

pub fn displayed_country(country: &crate::header::Country, selected: bool) -> PickerEntry<'_> {
    let name = country.display_name();
    let search = match name {
        Some(name) => format!("{} {}", name.to_lowercase(), country.tag.to_lowercase()),
        None => country.tag.to_lowercase(),
    };
    PickerEntry {
        key: &country.tag,
        name,
        name_missing: country.name_missing.as_deref(),
        tag: Some(&country.tag),
        accessible: Cow::Owned(country.label()),
        search,
        art: country.art.as_ref(),
        swatch: None,
        leading_icon: None,
        note: None,
        selected,
        is_unset: false,
        ruled: false,
    }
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
        swatch: None,
        leading_icon: Some(icon),
        note: None,
        selected,
        is_unset: true,
        ruled: false,
    }
}

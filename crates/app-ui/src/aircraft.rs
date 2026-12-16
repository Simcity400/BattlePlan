
use app_state::app::AppEvent;
use app_state::map::{AircraftState, AircraftStatus, Camera, MapEvent, MapSurface};
use egui::{Id, Pos2, Rect, Vec2, WidgetInfo, WidgetType};
use taffy::prelude::*;
use native_air::aircraft_catalogue::{
    AircraftEntry, AircraftKind, CatalogueIndex, CataloguePage, CatalogueQuery, Origin, OriginFilter, UNKNOWN_ORIGIN_TEXT, model_label,
};
use scene_style::{SpaceRole, TypeRole};

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, Size};
use crate::menu::{Menu, build};
use crate::icons::Icon;

pub const AIRCRAFT: &str = "Aircraft";
pub const FREE_CAMERA_LABEL: &str = "Free Camera";
pub const FREE_CAMERA: &str = "Choose an aircraft";
pub const CHOOSE_AIRCRAFT: &str = "Choose an aircraft";
pub const SEARCH_PLACEHOLDER: &str = "Search Aircraft, Equipment Or Country";
pub const SEARCH_LABEL: &str = "Search aircraft";
pub const ORIGINS_LABEL: &str = "Where the aircraft come from";
pub const ALL_ORIGINS: &str = "All";
pub const VANILLA: &str = "Vanilla";
pub const MODDED: &str = "Modded";
pub const INCLUDE_ALL_INSTALLED_MODS: &str = "Include all installed mods";
pub const READING_AIRCRAFT: &str = crate::missing::BUSY;
pub const NO_MATCH: &str = "No aircraft match the search.";
pub const NO_ORIGIN_MATCH: &str = "No aircraft come from here.";
pub const NO_AIRCRAFT: &str = "There are no aircraft to list.";
pub const NO_ANIMATION: &str = "No animation";
pub const CANT_BE_FLOWN: &str = "Can’t be flown";
pub const EJECT_LABEL: &str = "Go back to the free camera";
pub const EJECT_TOOLTIP: &str = "Back to the Free Camera";
pub const CLOSE_LABEL: &str = "Close the aircraft list";
pub const CLOSE_TOOLTIP: &str = "Close";
pub const CLICK_TO_EJECT: &str = "Click again to go back to the free camera";
pub use app_base::aircraft_state::NO_GAME_FOLDERS;
pub const AIRCRAFT_LIST: &str = "Aircraft List";

pub fn trigger_id() -> Id {
    Id::new("aircraft_picker_trigger")
}

pub fn popover_id() -> Id {
    Id::new("aircraft_picker_popover")
}

pub fn search_id() -> Id {
    Id::new("aircraft_picker_search")
}

pub fn eject_id() -> Id {
    Id::new("aircraft_picker_eject")
}

pub fn close_id() -> Id {
    Id::new("aircraft_picker_close")
}

pub fn retry_id() -> Id {
    Id::new("aircraft_picker_retry")
}

pub fn origins_id() -> Id {
    Id::new("aircraft origins")
}

pub fn row_id(model_name: &str) -> Id {
    Id::new(("aircraft_row", model_name))
}

pub fn refused_group_id() -> Id {
    Id::new("aircraft_refused_group")
}

fn trigger_rect_id() -> Id {
    Id::new("aircraft_picker_trigger_rect")
}

fn was_open_id() -> Id {
    Id::new("aircraft_picker_was_open")
}

fn opener_id() -> Id {
    Id::new("aircraft_picker_opener")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerState {
    Free,
    Loading,
    Ready,
    Refused,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusLine {
    pub text: String,
    pub alert: bool,
}

pub fn trigger_state(chosen: Option<&str>, status: Option<&AircraftStatus>) -> TriggerState {
    let Some(name) = chosen else { return TriggerState::Free };
    match status.filter(|status| status.aircraft.as_deref() == Some(name)) {
        Some(status) => match status.state {
            AircraftState::Loading => TriggerState::Loading,
            AircraftState::Ready => TriggerState::Ready,
            AircraftState::Refused(_) => TriggerState::Refused,
        },
        None => TriggerState::Loading,
    }
}

pub fn status_line(chosen_name: Option<&str>, chosen_title: Option<&str>, status: Option<&AircraftStatus>) -> Option<StatusLine> {
    let Some(name) = chosen_name else {
        return Some(StatusLine { text: FREE_CAMERA.to_owned(), alert: false });
    };
    let title = chosen_title.map(str::to_owned).unwrap_or_else(|| model_label(name));
    match status.filter(|status| status.aircraft.as_deref() == Some(name)) {
        None | Some(AircraftStatus { state: AircraftState::Loading, .. }) => Some(StatusLine {
            text: format!("{title} {}", crate::missing::BUSY),
            alert: false,
        }),
        Some(AircraftStatus { state: AircraftState::Ready, .. }) => Some(StatusLine {
            text: format!("Flying {title}"),
            alert: false,
        }),
        Some(AircraftStatus { state: AircraftState::Refused(reason), .. }) => {
            crate::missing::met(&title, reason, None);
            Some(StatusLine {
                text: format!("{title} can’t be flown. Flying as a free camera."),
                alert: true,
            })
        }
    }
}

pub use app_base::aircraft_state::{AircraftPicker, BuiltCatalogue, JobResult, JobSpec, LoadedCatalogue, Scope, distinct_tags, load_catalogue};
pub use app_base::ui_types::{AircraftAction as Action, AircraftView as View};

fn chosen_title(camera: &Camera, catalogue: Option<&CatalogueIndex>) -> Option<String> {
    let name = camera.aircraft.as_deref()?;
    Some(catalogue.and_then(|index| index.entry_by_name(name)).map_or_else(|| model_label(name), |entry| entry.label.clone()))
}

pub fn chip(camera: &Camera, view: &View<'_>) -> crate::frame::AircraftChip {
    let chosen_name = camera.aircraft.as_deref();
    let title = chosen_title(camera, view.catalogue);
    let spoken = match &title {
        Some(title) => format!("{AIRCRAFT}: {title}"),
        None => format!("{AIRCRAFT}: none, free camera"),
    };
    let tip = status_line(chosen_name, title.as_deref(), view.status).map_or_else(|| CHOOSE_AIRCRAFT.to_owned(), |line| line.text);
    let dot = match trigger_state(chosen_name, view.status) {
        TriggerState::Loading => Some(crate::frame::Dot::Busy),
        TriggerState::Refused => Some(crate::frame::Dot::Refused),
        TriggerState::Free | TriggerState::Ready => None,
    };
    crate::frame::AircraftChip { title: title.unwrap_or_else(|| FREE_CAMERA_LABEL.to_owned()), spoken, tip, open: view.open, dot }
}

pub fn anchor_at(ctx: &egui::Context, rect: Rect, open: bool, opener: Id) {
    ctx.data_mut(|data| {
        data.insert_temp(trigger_rect_id(), rect);
        data.insert_temp(opener_id(), opener);
    });
    let was_open = ctx.data(|data| data.get_temp::<bool>(was_open_id())).unwrap_or(false);
    if was_open && !open {
        ctx.memory_mut(|memory| memory.request_focus(opener));
        ctx.data_mut(|data| data.insert_temp(was_open_id(), false));
    }
}

pub fn popover(ctx: &egui::Context, kit: &Kit, camera: &Camera, view: &View<'_>, countries: &[crate::header::Country], acts: &mut Vec<Act>) {
    let anchor = ctx
        .data(|data| data.get_temp::<Rect>(trigger_rect_id()))
        .unwrap_or_else(|| Rect::from_min_size(Pos2::new(kit.space(SpaceRole::Sm), kit.c.header_height), Vec2::new(kit.c.aircraft_trigger_fallback_width, kit.c.tab_height)));
    let was_open = ctx.data(|data| data.get_temp::<bool>(was_open_id())).unwrap_or(false);
    let mut query = view.query.to_owned();
    let meta = view.catalogue.and_then(|index| index.page(&CatalogueQuery { query: view.query.to_owned(), first: 0, count: 1, origin: view.origin.cloned() }).ok());
    let c = kit.c;
    let config = kit_ui::PopoverConfig::new(popover_id(), kit_ui::AnchorRect::of(anchor), AIRCRAFT_LIST).align(kit_ui::PopoverAlign::End).width(c.aircraft_popover_width).padding(Vec2::splat(c.widget_menu_pad)).opener(Some(ctx.data(|data| data.get_temp::<Id>(opener_id())).unwrap_or_else(trigger_id)));
    let out = crate::menu::popover(ctx, kit, config, |m| {
        let c = m.kit.c;
        header_bar(m, camera, acts);
        if let Some(page) = &meta {
            origin_tabs(m, page, view.origin, acts);
        }
        m.boxed(Style { padding: build::pad(c.picker_search_inset, c.picker_search_inset), ..build::row(0.0) }, |m| {
            let field = m.field(search_id(), &mut query, SEARCH_LABEL, SEARCH_PLACEHOLDER, Some(Icon::Search));
            if !was_open {
                field.request_focus();
            }
        });
        if query != view.query {
            acts.push(Act::Aircraft(Action::Query(query)));
        }
        if view.origin == Some(&OriginFilter::Modded) {
            let flip = m.setting_row(INCLUDE_ALL_INSTALLED_MODS, build::Height::Row, |m| {
                m.switch(Id::new("include all installed aircraft mods"), view.include_installed, INCLUDE_ALL_INSTALLED_MODS, crate::components::Availability::Open)
            });
            if let Some(include) = flip.to {
                acts.push(Act::Aircraft(Action::IncludeInstalled(include)));
            }
            if view.include_installed && view.loading {
                m.note("Reading installed mods…");
            }
        }
        if camera.aircraft.is_some() {
            status_strip(m, camera, view);
        }
        if let Some(why) = view.failed {
            failure_banner(m, COULD_NOT_LOAD, Some(why), true, acts);
        } else if let (Some(index), Some(page)) = (view.catalogue, &meta) {
            free_camera_row(m, camera, acts);
            catalogue_list(m, camera, view, index, page, countries, acts);
        } else {
            m.boxed(Style { padding: build::pad(m.kit.menu.pad_x, m.kit.menu.pad_y), ..build::row(0.0) }, |m| m.note(READING_AIRCRAFT));
        }
    });
    ctx.data_mut(|data| data.insert_temp(was_open_id(), true));
    if out.closed {
        kit_ui::popover_close(ctx, popover_id(), false);
        acts.push(Act::Aircraft(Action::Close));
    }
}

pub const COULD_NOT_LOAD: &str = "Couldn’t load aircraft.";

fn header_bar(m: &mut Menu<'_>, camera: &Camera, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    m.boxed(Style { size: taffy::Size { width: auto(), height: length(m.kit.menu.heading_height) }, padding: build::pad(m.kit.menu.pad_x, 0.0), ..build::row(c.menu_item_gap) }, |m| {
        m.label(AIRCRAFT, c.heading_font, c.overlay_ink, false);
        if camera.aircraft.is_some() && m.icon_button(eject_id(), Icon::Eject, EJECT_LABEL, false, crate::components::Availability::Open).clicked() {
            acts.push(Act::app(AppEvent::Map(MapSurface::Page, MapEvent::Camera(camera.with_aircraft(None)))));
        }
        if m.icon_button(close_id(), Icon::Close, CLOSE_LABEL, false, crate::components::Availability::Open).clicked() {
            acts.push(Act::Aircraft(Action::Close));
        }
    });
}

fn origin_tabs(m: &mut Menu<'_>, page: &CataloguePage, selected: Option<&OriginFilter>, acts: &mut Vec<Act>) {
    let vanilla = page.origins.iter().filter(|entry| matches!(entry.origin, Origin::Game { .. })).map(|entry| entry.count).sum::<u32>();
    let modded = page.origins.iter().filter(|entry| matches!(entry.origin, Origin::Mod { .. })).map(|entry| entry.count).sum::<u32>();
    let filters = [None, Some(OriginFilter::Game), Some(OriginFilter::Modded)];
    let labels = [format!("{ALL_ORIGINS} ({})", page.found), format!("{VANILLA} ({vanilla})"), format!("{MODDED} ({modded})")];
    let at = filters.iter().position(|filter| filter.as_ref() == selected);
    let shown: Vec<&str> = labels.iter().map(String::as_str).collect();
    let picked = m.boxed(Style { padding: build::pad(m.kit.menu.pad_x, m.kit.menu.pad_y), ..build::row(0.0) }, |m| m.segments(origins_id(), &crate::menu::build::Segments::new(ORIGINS_LABEL, &shown, at).wrap()));
    if let Some(index) = picked {
        acts.push(Act::Aircraft(Action::Origin(filters[index].clone())));
    }
}

fn status_strip(m: &mut Menu<'_>, camera: &Camera, view: &View<'_>) {
    let title = chosen_title(camera, view.catalogue);
    let Some(line) = status_line(camera.aircraft.as_deref(), title.as_deref(), view.status) else { return };
    if line.alert {
        failure_banner(m, &line.text, None, false, &mut Vec::new());
    } else {
        let c = m.kit.c;
        m.boxed(Style { padding: build::pad(m.kit.menu.pad_x, m.kit.menu.pad_y), ..build::column(0.0) }, |m| m.said(&line.text, TypeRole::Label, c.overlay_quiet_ink, egui::accesskit::Role::Status));
    }
}

fn failure_banner(m: &mut Menu<'_>, message: &str, detail: Option<&str>, retry: bool, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let band = m.add(Style { padding: build::pad(c.notice_pad_x, c.notice_pad_y), margin: taffy::Rect { left: length(0.0), right: length(0.0), top: length(m.kit.menu.compact_pad), bottom: length(m.kit.menu.compact_pad) }, ..build::row(c.notice_gap) }, crate::menu::Kind::Fill { role: c.error_band, radius: m.kit.tokens.radius.get(c.control_radius), opacity: c.notice_opacity });
    m.inside(band, |m| {
        m.icon(Icon::Alert, m.kit.menu.icon, c.negative_ink, false);
        m.boxed(build::grow(build::column(c.menu_item_gap)), |m| {
            m.said(message, TypeRole::Body, c.overlay_ink, egui::accesskit::Role::Alert);
            if let Some(detail) = detail.filter(|text| !text.is_empty()) {
                m.wrapped(detail, TypeRole::Label, c.overlay_quiet_ink);
            }
            if retry && m.boxed(build::row(0.0), |m| m.button_as(retry_id(), Kind::Secondary, Size::Small, None, crate::chrome::TRY_AGAIN, true)).clicked() {
                acts.push(Act::Aircraft(Action::Retry));
            }
        });
    });
}

fn free_camera_row(m: &mut Menu<'_>, camera: &Camera, acts: &mut Vec<Act>) {
    let free = camera.aircraft.is_none();
    let c = m.kit.c;
    let state = build::RowState { selected: free, ..Default::default() };
    let style = Style { size: taffy::Size { width: auto(), height: length(m.kit.menu.row_height) }, padding: build::pad(c.row_pad_x, 0.0), ..build::row(m.kit.space(SpaceRole::Sm)) };
    let (response, ()) = m.menu_row(Id::new("aircraft free camera row"), &state, style, |m, _| {
        m.icon(Icon::Eye, m.kit.menu.icon, c.overlay_ink, false);
        m.label(FREE_CAMERA_LABEL, c.heading_font, c.overlay_ink, false);
        if free {
            m.icon(Icon::Check, m.kit.menu.icon, c.overlay_ink, false);
        }
    });
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, free, FREE_CAMERA_LABEL));
    if response.clicked() && !free {
        acts.push(Act::app(AppEvent::Map(MapSurface::Page, MapEvent::Camera(camera.with_aircraft(None)))));
        kit_ui::popover_close(&m.ctx(), popover_id(), false);
        acts.push(Act::Aircraft(Action::Close));
    }
}

fn catalogue_list(m: &mut Menu<'_>, camera: &Camera, view: &View<'_>, index: &CatalogueIndex, meta: &CataloguePage, countries: &[crate::header::Country], acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let matching = meta.matching as usize;
    let flyable = meta.flyable as usize;
    if matching == 0 {
        let empty = if !view.query.trim().is_empty() {
            NO_MATCH
        } else if view.origin.is_some() {
            NO_ORIGIN_MATCH
        } else {
            NO_AIRCRAFT
        };
        m.boxed(Style { padding: build::pad(m.kit.menu.pad_x, m.kit.menu.pad_y), ..build::row(0.0) }, |m| m.note(empty));
        return;
    }
    let has_refused = flyable < matching;
    let total_rows = matching + usize::from(has_refused);
    let entry_index = |virtual_row: usize| -> Option<usize> {
        if !has_refused {
            return Some(virtual_row);
        }
        match virtual_row.cmp(&flyable) {
            std::cmp::Ordering::Less => Some(virtual_row),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => Some(virtual_row - 1),
        }
    };
    let ctx = m.ctx();
    let list = Id::new("aircraft_picker_scroll");
    let row_height = c.aircraft_row_height;
    let height = c.picker_height.min(total_rows as f32 * row_height);
    let offset = crate::menu::build::offset_of(&ctx, list);
    let first = (offset / row_height).floor() as usize;
    let last = (((offset + height) / row_height).ceil() as usize + 1).min(total_rows);
    let shown: Vec<usize> = (first.min(total_rows)..last).filter_map(entry_index).collect();
    let slice = match (shown.first(), shown.last()) {
        (Some(&a), Some(&z)) => index.page(&CatalogueQuery { query: view.query.to_owned(), first: a as u32, count: (z - a + 1) as u32, origin: view.origin.cloned() }).ok(),
        _ => None,
    };
    let visible_tags = slice.as_ref().map(|page| distinct_tags(&page.entries)).unwrap_or_default();
    m.list(list, total_rows, row_height, c.picker_height, |m, virtual_row| match entry_index(virtual_row) {
        None => {
            let heading = if meta.refusals.len() == 1 && meta.refusals[0].kind == native_air::aircraft_catalogue::RefusalKind::OutsideReplay {
                "Installed outside this replay"
            } else {
                CANT_BE_FLOWN
            };
            let label = format!("{heading} · {}", meta.refused_count());
            m.boxed(Style { size: taffy::Size { width: auto(), height: length(row_height) }, padding: build::pad(c.row_pad_x, 0.0), align_items: AlignItems::CENTER, ..build::row(0.0) }, |m| m.group(&label));
        }
        Some(at) => {
            if let Some(page) = &slice
                && let Some(entry) = at.checked_sub(page.first as usize).and_then(|offset| page.entries.get(offset))
            {
                aircraft_row(m, camera, view, entry, countries, acts);
            } else {
                m.space(row_height);
            }
        }
    });
    if visible_tags != view.visible_tags {
        acts.push(Act::Aircraft(Action::VisibleTags(visible_tags)));
    }
}

fn aircraft_row(m: &mut Menu<'_>, camera: &Camera, view: &View<'_>, entry: &AircraftEntry, countries: &[crate::header::Country], acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let refused = entry.refusal.as_ref();
    let flyable = refused.is_none();
    let installed = match &entry.origin {
        Some(Origin::Mod { id, .. }) if id.starts_with("visual:") => Some(id.as_str()),
        _ => None,
    };
    let picked = (installed.is_none() || flyable) && camera.aircraft.as_deref() == Some(entry.name.as_str());
    let (origin_text, origin_tip) = match &entry.origin {
        Some(origin) => origin.source_text(),
        None => (UNKNOWN_ORIGIN_TEXT, None),
    };
    let accessible = match refused {
        Some(refusal) => format!("{}, {}, {}", entry.label, origin_text, refusal.kind.picker_text()),
        None => format!("{}, {}", entry.label, origin_text),
    };
    let title = if entry.kind == AircraftKind::Mesh { format!("{} · {NO_ANIMATION}", entry.label) } else { entry.label.clone() };
    let also = entry.also_titles();
    let detail = entry.origin.as_ref().map(|_| origin_text);
    let style = Style { size: taffy::Size { width: auto(), height: length(c.aircraft_row_height) }, padding: build::pad(c.row_pad_x, 0.0), ..build::row(m.kit.space(SpaceRole::Sm)) };
    let state = crate::menu::build::RowState { selected: picked, availability: crate::components::Availability::held_if(!flyable, ""), ..Default::default() };
    let (response, ()) = m.menu_row(installed.map_or_else(|| row_id(&entry.name), |id| Id::new(("installed aircraft", id, &entry.name))), &state, style, |m, _| {
        m.boxed(Style { size: build::sq(c.aircraft_tile_width, c.aircraft_tile_height), align_items: AlignItems::CENTER, justify_content: JustifyContent::CENTER, flex_shrink: 0.0, ..Default::default() }, |m| match entry.country.as_deref() {
            Some(tag) => {
                let art = countries.iter().find(|country| country.tag == tag).map(|country| country.art.as_ref());
                let art = match art {
                    Some(handle) => crate::components::picker::flag_art(handle, tag),
                    None if view.flags.get(tag).is_some_and(Result::is_ok) => {
                        crate::components::picker::flag_art(Some(&app_base::aircraft_state::fallback_flag_handle(tag)), tag)
                    }
                    None => {
                        m.icon(Icon::Plane, m.kit.menu.icon, c.overlay_quiet_ink, !flyable);
                        return;
                    }
                };
                m.flag(art, c.aircraft_flag_width, c.aircraft_flag_height);
            }
            None => m.icon(Icon::Plane, m.kit.menu.icon, c.overlay_quiet_ink, !flyable),
        });
        m.boxed(build::grow(build::column(0.0)), |m| {
            m.label(&title, c.button_font, if flyable { c.row_ink } else { c.overlay_quiet_ink }, false);
            if let Some(refusal) = refused.filter(|refusal| {
                refusal.kind != native_air::aircraft_catalogue::RefusalKind::OutsideReplay
            }) {
                m.label(refusal.kind.picker_text(), TypeRole::Label, c.overlay_quiet_ink, false);
            } else if let Some(detail) = detail {
                m.label(detail, TypeRole::Label, c.overlay_quiet_ink, false);
            }
        });
        if picked {
            match trigger_state(Some(&entry.name), view.status) {
                TriggerState::Ready => m.icon(Icon::Check, c.popover_icon_slot, c.row_ink, false),
                TriggerState::Refused => m.icon(Icon::Alert, c.popover_icon_slot, c.negative_ink, false),
                TriggerState::Loading | TriggerState::Free => m.text(LOADING_MARK, c.button_font, c.overlay_quiet_ink),
            }
        }
    });
    response.widget_info(|| if flyable { WidgetInfo::selected(WidgetType::Button, true, picked, accessible.as_str()) } else { WidgetInfo::labeled(WidgetType::Button, false, accessible.as_str()) });
    let mut tips = Vec::new();
    if picked && flyable {
        tips.push(CLICK_TO_EJECT.to_owned());
    }
    if let Some(refusal) = refused.filter(|refusal| {
        refusal.kind == native_air::aircraft_catalogue::RefusalKind::OutsideReplay
    }) {
        tips.push(refusal.kind.picker_text().to_owned());
    }
    if let Some(origin_tip) = origin_tip {
        tips.push(origin_tip);
    } else if entry.origin.is_none() {
        tips.push(native_air::aircraft_catalogue::UNKNOWN_ORIGIN_TOOLTIP.to_owned());
    }
    if !also.is_empty() {
        tips.push(format!("Also {}", also.join(", ")));
    }
    let response = if tips.is_empty() { response } else { kit_ui::on_hover_tooltip(response, &m.kit, &tips.join("\n"), false) };
    if flyable && response.clicked() {
        let next = if picked { None } else { Some(entry.name.clone()) };
        acts.push(Act::app(AppEvent::Map(MapSurface::Page, MapEvent::Camera(camera.with_aircraft(next)))));
        kit_ui::popover_close(&m.ctx(), popover_id(), false);
        acts.push(Act::Aircraft(Action::Close));
    }
}

pub const LOADING_MARK: &str = "…";

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    use super::*;
    use app_state::session::{Joins, RecordingId, Role};
    use native_air::aircraft_catalogue::{Origin, PresentationVersion, Refusal, RefusalKind};

    fn sample_scope(role: u16, recording: &str, revision: &str, game: Option<&str>) -> Scope {
        Scope {
            role: Role(role),
            recording: RecordingId(recording.to_owned()),
            revision: revision.to_owned(),
            joins: Joins::default(),
            game: game.map(PathBuf::from),
            user: game.map(|g| PathBuf::from(format!("{g}-user"))),
        }
    }

    fn sample_index(revision: &str) -> Arc<CatalogueIndex> {
        let version = PresentationVersion {
            recording_revision: revision.to_owned(),
            content_stack_key: [3; 32],
            visual_mods: Vec::new(),
            visual_revision: String::new(),
            language: "english".to_owned(),
        };
        let vanilla = Origin::Game { dlc: None };
        let entries = vec![
            AircraftEntry {
                name: "zz_kestrel_entity".into(),
                kind: AircraftKind::Entity,
                label: "Sky Kestrel".into(),
                titles: vec!["Sky Kestrel".into()],
                variants: Vec::new(),
                country: Some("ZZA".into()),
                references: Vec::new(),
                refusal: None,
                origin: Some(vanilla.clone()),
            },
            AircraftEntry {
                name: "zz_broken_entity".into(),
                kind: AircraftKind::Unregistered,
                label: "Broken Gull".into(),
                titles: vec!["Broken Gull".into()],
                variants: Vec::new(),
                country: Some("ZZB".into()),
                references: Vec::new(),
                refusal: Some(Refusal { kind: RefusalKind::NoGeometry, reason: "it names no pdxmesh".into() }),
                origin: Some(vanilla.clone()),
            },
        ];
        Arc::new(CatalogueIndex::new(version, entries, vec![vanilla], Vec::new()))
    }

    #[test]
    fn stale_jobs_are_cancelled_and_dropped_on_role_revision_and_folder_switches() {
        let mut picker = AircraftPicker::default();
        let scope_a = sample_scope(0, "camp-a", "rev-1", Some("/game"));
        picker.sync_scope(Some(scope_a.clone()));
        picker.open();

        let job1 = picker.next_job().expect("first job starts when opened");
        assert!(!job1.cancel.load(Ordering::Acquire));
        assert!(picker.next_job().is_none(), "no duplicate job while one is in flight");

        let scope_b = sample_scope(1, "camp-b", "rev-2", Some("/game"));
        picker.sync_scope(Some(scope_b.clone()));
        assert!(job1.cancel.load(Ordering::Acquire), "switching role cancels the previous scan");

        let job2 = picker.next_job().expect("new job starts for the switched role");
        assert_ne!(job1.job_id, job2.job_id);

        assert!(
            !picker.finish(JobResult {
                job_id: job1.job_id,
                scope: scope_a,
                outcome: Ok(LoadedCatalogue::from_index(sample_index("rev-1"))),
            }),
            "late result from the old role is rejected as stale"
        );
        assert_eq!(picker.stale_dropped, 1);
        assert!(picker.catalogue().is_none(), "stale job never populates the new campaign's catalogue");

        assert!(picker.finish(JobResult {
            job_id: job2.job_id,
            scope: scope_b.clone(),
            outcome: Ok(LoadedCatalogue::from_index(sample_index("rev-2"))),
        }));
        assert_eq!(picker.catalogue().unwrap().version().recording_revision, "rev-2");

        let scope_rev3 = sample_scope(1, "camp-b", "rev-3", Some("/game"));
        picker.sync_scope(Some(scope_rev3.clone()));
        assert!(picker.catalogue().is_none(), "revision switch invalidates the previous catalogue");
        let job3 = picker.next_job().expect("revision switch starts a new catalogue build");
        assert!(
            !picker.finish(JobResult {
                job_id: job2.job_id,
                scope: scope_b,
                outcome: Err("late failure".into()),
            }),
            "late error from an older revision cannot overwrite the active revision"
        );
        assert!(picker.failed().is_none());
        assert!(picker.finish(JobResult {
            job_id: job3.job_id,
            scope: scope_rev3,
            outcome: Ok(LoadedCatalogue::from_index(sample_index("rev-3"))),
        }));
        assert_eq!(picker.catalogue().unwrap().version().recording_revision, "rev-3");
    }

    #[test]
    fn missing_game_folders_report_named_failure_and_retry_recovers_when_configured() {
        let mut picker = AircraftPicker::default();
        picker.sync_scope(Some(sample_scope(0, "camp-a", "rev-1", None)));
        picker.open();
        assert!(picker.next_job().is_none(), "missing folders refuse immediately without spawning a worker");
        assert_eq!(picker.failed(), Some(NO_GAME_FOLDERS));

        picker.sync_scope(Some(sample_scope(0, "camp-a", "rev-1", Some("/game"))));
        assert!(picker.failed().is_none(), "configuring folders clears the refusal");
        let job = picker.next_job().expect("configuring folders starts a real load");
        assert!(picker.finish(JobResult {
            job_id: job.job_id,
            scope: job.scope,
            outcome: Err("temporary read failure".into()),
        }));
        assert_eq!(picker.failed(), Some("temporary read failure"));
        assert!(picker.apply(Action::Retry));
        assert!(picker.failed().is_none());
        assert!(picker.next_job().is_some(), "Retry starts a fresh job");
    }

    #[test]
    fn status_line_and_trigger_state_cover_free_loading_ready_and_refused() {
        assert_eq!(trigger_state(None, None), TriggerState::Free);
        assert_eq!(status_line(None, None, None).unwrap().text, FREE_CAMERA);

        assert_eq!(trigger_state(Some("zz_kestrel_entity"), None), TriggerState::Loading);
        let loading = status_line(Some("zz_kestrel_entity"), Some("Sky Kestrel"), None).unwrap();
        assert!(!loading.alert && loading.text == format!("Sky Kestrel {}", crate::missing::BUSY));

        let ready_status = AircraftStatus { aircraft: Some("zz_kestrel_entity".into()), state: AircraftState::Ready };
        assert_eq!(trigger_state(Some("zz_kestrel_entity"), Some(&ready_status)), TriggerState::Ready);
        let ready = status_line(Some("zz_kestrel_entity"), Some("Sky Kestrel"), Some(&ready_status)).unwrap();
        assert!(!ready.alert && ready.text == "Flying Sky Kestrel");

        let refused_status = AircraftStatus {
            aircraft: Some("zz_kestrel_entity".into()),
            state: AircraftState::Refused("missing mesh file".into()),
        };
        assert_eq!(trigger_state(Some("zz_kestrel_entity"), Some(&refused_status)), TriggerState::Refused);
        let recording = std::sync::Arc::new(unheld::Unheld::default());
        let refused = {
            let _entered = recording.enter();
            status_line(Some("zz_kestrel_entity"), Some("Sky Kestrel"), Some(&refused_status)).unwrap()
        };
        assert!(refused.alert && refused.text.contains("can’t be flown") && !refused.text.contains("missing mesh file"), "the button says it cannot be flown and never why: {refused:?}");
        let met: Vec<(String, Vec<String>)> = recording.groups().into_iter().map(|g| (g.reason, g.data.into_iter().map(|(data, _)| data).collect())).collect();
        assert_eq!(met, [("missing mesh file".to_owned(), vec!["Sky Kestrel".to_owned()])], "the reason goes to the recording details collector under the aircraft");

        let wrong_aircraft = AircraftStatus { aircraft: Some("other_entity".into()), state: AircraftState::Ready };
        assert_eq!(trigger_state(Some("zz_kestrel_entity"), Some(&wrong_aircraft)), TriggerState::Loading, "status for a different aircraft is treated as loading");
    }
}

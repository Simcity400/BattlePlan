use std::collections::BTreeMap;

use app_state::app::{App, AppEvent};
use app_state::frame::{Frames, FramesEvent, Popover};
use app_state::layout::{Change, OptionEntry, OptionKind, OptionValue, Placement, PlacementId, TimeKind, TimeMode, ViewEntry, ViewRef};
use app_state::pages::{PageTask, PagesEvent, Panel, SaveAs, Shift};
use app_state::playback::{PlaybackEvent, Speed};
use egui::{Color32, CornerRadius, Id, Order, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType};
use scene_style::TypeRole;

use crate::arrange::{
    ADD, ADD_BELOW, CANCEL, CHANGE_COUNTRIES, CHANGE_COUNTRY, CHOICES, CLEAR_COUNTRIES, CLEAR_COUNTRY, CLOSE, CLOSE_PICKER, CONFIRM_DELETE, CONFIRM_DISCARD, CONFIRM_RESET, CountryChooser,
    DELETE_PAGE, EDIT, FIND_VIEW, FOLLOW_HEADER, LAYOUT_MENU, NAME, NOT_AVAILABLE, NOT_READ_YET, NOTHING_TO_CHOOSE, PAGE_MENU, REMOVE, RENAME, RESET_PAGES, RESET_WIDGET, SAVE, SAVE_NEW, Spot,
    TITLE, UNDO, ZOOM, editing, own_views, view_name,
};
use crate::components::{
    self as kit_ui, AnchorRect, Confirmation, Kind, Kit, MenuItem, PopoverAlign, PopoverConfig, PopoverHeadingActions, PopoverScope, Size, SurfaceLevel,
};
use crate::chrome::Act;
use crate::icons::{self, Icon};

pub const NO_COUNTRY_CHOICE: &str = "This view has no country choice.";
pub const ICON_CUSTOM_NOT_BUILT: &str = "Custom widget icons aren’t built in the native app yet.";

const WIDGET_SETTINGS_WIDTH: f32 = 300.0;
const WIDGET_COUNTRIES_WIDTH: f32 = 300.0;
const WIDGET_TIME_WIDTH: f32 = 296.0;
const WIDGET_VIEW_WIDTH: f32 = 172.0;
const LAYOUT_MENU_WIDTH: f32 = 240.0;
const SPEED_POPOVER_WIDTH: f32 = 336.0;
const SPEED_BUTTON_HEIGHT: f32 = 32.0;
const CATALOGUE_MAX_WIDTH: f32 = 1120.0;
const CATALOGUE_MAX_HEIGHT: f32 = 720.0;
const CATALOGUE_RAIL_WIDTH: f32 = 168.0;
const CATALOGUE_DETAILS_MIN: f32 = 380.0;
const CATALOGUE_DETAILS_MAX: f32 = 460.0;
const CATALOGUE_CARD_MIN_WIDTH: f32 = 96.0;
const CATALOGUE_CARD_HEIGHT: f32 = 92.0;
const CATALOGUE_CARD_GAP: f32 = 4.0;
const CATALOGUE_HIDE_DETAILS_BELOW: f32 = 900.0;

#[derive(Clone, Debug, PartialEq)]
pub struct IconMenu {
    pub placement: PlacementId,
    pub anchor: egui::Pos2,
    pub title: String,
    pub view: ViewRef,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum CatalogueFilter {
    All,
    OnPage,
    Category(String),
}

fn pages(event: PagesEvent) -> Act {
    Act::app(AppEvent::Pages(event))
}

fn frames(event: FramesEvent) -> Act {
    Act::app(AppEvent::Frames(event))
}

pub fn popover_name(popover: Popover) -> &'static str {
    match popover {
        Popover::Settings => "Widget settings",
        Popover::Countries => "Countries",
        Popover::Time => "Time",
        Popover::View => "View",
    }
}

pub fn matches(entry: &ViewEntry, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty() || view_name(entry).to_lowercase().contains(&query) || entry.category.to_lowercase().contains(&query)
}

pub fn picker_groups<'a>(catalogue: &'a app_state::layout::Catalogue, query: &str) -> Vec<(&'a str, Vec<&'a ViewEntry>)> {
    let mut groups: Vec<(&str, Vec<&ViewEntry>)> = Vec::new();
    for entry in catalogue.views.iter().filter(|entry| matches(entry, query)) {
        match groups.iter_mut().find(|(group, _)| *group == entry.category) {
            Some((_, entries)) => entries.push(entry),
            None => groups.push((entry.category.as_str(), vec![entry])),
        }
    }
    groups
}

pub fn drafted(ui: &Ui, id: Id, saved: String) -> String {
    if ui.memory(|memory| memory.has_focus(id)) {
        ui.data(|data| data.get_temp::<String>(id)).unwrap_or(saved)
    } else {
        saved
    }
}

pub fn keep(ui: &Ui, id: Id, text: &str) {
    ui.data_mut(|data| data.insert_temp(id, text.to_owned()));
}

pub fn page_menu(ui: &mut Ui, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    let id = Id::new("toolbar page menu");
    let trigger = kit_ui::button(ui, kit, Kind::Secondary, Size::Small, PAGE_MENU);
    if trigger.clicked() {
        kit_ui::popover_toggle(ui.ctx(), id, Some(trigger.id));
    }
    if kit_ui::popover_is_open(ui.ctx(), id) {
        page_popover(ui.ctx(), kit, app, id, AnchorRect::of(trigger.rect), acts);
    }
}

fn page_popover(ctx: &egui::Context, kit: &Kit, app: &App, id: Id, anchor: AnchorRect, acts: &mut Vec<Act>) {
    let document = app.pages().document();
    let shown = app.pages().shown().clone();
    let index = document.pages.iter().position(|page| page.id == shown).unwrap_or(0);
    let label = document.shown().label.clone();
    let delete_title = format!("Delete “{label}”?");
    let only_page = document.pages.len() <= 1;
    let items = [
        MenuItem::new(RENAME).icon(Icon::Edit),
        MenuItem::new("Move page left").icon(Icon::ChevronLeft).disabled(index == 0),
        MenuItem::new("Move page right").icon(Icon::ChevronRight).disabled(index + 1 >= document.pages.len()),
        MenuItem::new(DELETE_PAGE)
            .icon(Icon::Trash)
            .danger(true)
            .disabled(only_page)
            .hint(if only_page { "Keep at least one page" } else { "" })
            .confirm(Confirmation { title: &delete_title, detail: "Its widgets and layouts are removed.", action: CONFIRM_DELETE }),
        MenuItem::new(RESET_PAGES)
            .icon(Icon::Refresh)
            .danger(true)
            .confirm(Confirmation { title: "Reset all pages?", detail: "Every page returns to its default widgets.", action: "Reset all pages" }),
    ];
    let items: Vec<MenuItem<'_>> = items
        .into_iter()
        .map(|mut item| {
            if item.hint == Some("") {
                item.hint = None;
            }
            item
        })
        .collect();
    let out = kit_ui::context_menu(ctx, kit, id, anchor, "Page actions", &items);
    if let Some(chosen) = out.chosen {
        match chosen {
            0 => acts.push(pages(PagesEvent::BeginRename(shown))),
            1 => acts.push(pages(PagesEvent::MovePage(shown, Shift::Up))),
            2 => acts.push(pages(PagesEvent::MovePage(shown, Shift::Down))),
            3 => {
                acts.push(pages(PagesEvent::DeletePage(shown)));
                acts.push(pages(PagesEvent::Confirm));
            }
            4 => acts.push(pages(PagesEvent::ResetPages)),
            _ => {}
        }
    }
    if out.closed {
        kit_ui::popover_close(ctx, id, false);
    }
}

pub fn layout_menu(ui: &mut Ui, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    let id = Id::new("toolbar layout menu");
    let current = app.pages().document().shown().layout().name.clone();
    let trigger = kit_ui::button(ui, kit, Kind::Secondary, Size::Small, &format!("{LAYOUT_MENU}: {current}"));
    if trigger.clicked() {
        kit_ui::popover_toggle(ui.ctx(), id, Some(trigger.id));
    }
    if kit_ui::popover_is_open(ui.ctx(), id) {
        layout_popover(ui.ctx(), kit, app, id, AnchorRect::of(trigger.rect), acts);
    }
}

fn layout_popover(ctx: &egui::Context, kit: &Kit, app: &App, id: Id, anchor: AnchorRect, acts: &mut Vec<Act>) {
    let page = app.pages().document().shown();
    let edit = editing(app).is_some();
    let config = PopoverConfig::new(id, anchor, "Saved layouts")
        .align(PopoverAlign::End)
        .width(LAYOUT_MENU_WIDTH)
        .padding(Vec2::splat(6.0))
        .opener(kit_ui::popover_opener(ctx, id));
    let out = kit_ui::popover(ctx, kit, config, |ui, scope| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            kit_ui::group(ui, kit, "Saved layouts");
        });
        ui.add_space(2.0);
        let mut enabled_ids = Vec::new();
        let mut first_response = None;
        for layout in &page.layouts {
            let checked = layout.id == page.current;
            let response = kit_ui::menu_row(ui, kit, &MenuItem::new(&layout.name).checked(checked));
            enabled_ids.push(response.id);
            if first_response.is_none() || checked {
                first_response = Some(response.clone());
            }
            if response.clicked() {
                if layout.id != page.current {
                    acts.push(pages(PagesEvent::ChooseLayout(layout.id)));
                }
                scope.close();
            }
        }
        if page.layouts.len() > 1 {
            kit_ui::menu_separator(ui, kit);
            for layout in &page.layouts {
                let delete_label = format!("Delete “{}”", layout.name);
                let response = kit_ui::menu_row(ui, kit, &MenuItem::new(&delete_label).icon(Icon::Trash).danger(true));
                enabled_ids.push(response.id);
                if response.clicked() {
                    acts.push(pages(PagesEvent::DeleteLayout(layout.id)));
                    scope.close();
                }
            }
        }
        kit_ui::menu_separator(ui, kit);
        let action_item = if edit {
            MenuItem::new("Save layout…").icon(Icon::Check)
        } else {
            MenuItem::new(EDIT).icon(Icon::Edit)
        };
        let action_resp = kit_ui::menu_row(ui, kit, &action_item);
        enabled_ids.push(action_resp.id);
        if action_resp.clicked() {
            acts.push(pages(if edit { PagesEvent::Done } else { PagesEvent::Edit }));
            scope.close();
        }
        if let Some(first) = first_response {
            scope.autofocus(&first);
        }
        kit_ui::menu_keys(ctx, &enabled_ids);
    });
    if out.closed {
        kit_ui::popover_close(ctx, id, false);
    }
}

pub fn speed_menu(ui: &mut Ui, kit: &Kit, current: Speed, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let id = Id::new("transport speed popover");
    let label = current.label();
    let enabled = ui.is_enabled();
    let size = Vec2::new(c.combo_width, c.icon_button_size);
    let (rect, response) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label.as_str()));
    let open = kit_ui::popover_is_open(ui.ctx(), id);
    let fill = if !enabled {
        Color32::TRANSPARENT
    } else if response.is_pointer_button_down_on() || open {
        kit.ink(c.button_press_band)
    } else if response.hovered() || response.has_focus() {
        kit.ink(c.button_hover_band)
    } else {
        kit.ink(c.button_band)
    };
    let radius = kit.radius(c.chip_radius);
    ui.painter().rect_filled(rect, radius, fill);
    ui.painter().rect_stroke(rect, radius, Stroke::new(c.control_stroke, kit.ink(c.control_line)), StrokeKind::Inside);
    if response.has_focus() {
        ui.painter().rect_stroke(rect, radius, Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Outside);
    }
    let text_ink = if enabled { kit.ink(c.button_ink) } else { kit.faded(c.button_ink, c.disabled_opacity) };
    let chevron_ink = if enabled { kit.ink(c.quiet_ink) } else { kit.faded(c.quiet_ink, c.disabled_opacity) };
    let galley = ui.painter().layout_no_wrap(label, kit.font(c.button_font), text_ink);
    ui.painter().galley(egui::pos2(rect.left() + c.button_small_pad_x, rect.center().y - galley.size().y * 0.5), galley, text_ink);
    let chevron_rect = egui::Rect::from_center_size(egui::pos2(rect.right() - c.button_small_pad_x - 6.0, rect.center().y), Vec2::splat(12.0));
    icons::paint(ui.painter(), chevron_rect, Icon::ChevronDown, chevron_ink);
    if enabled && response.clicked() {
        kit_ui::popover_toggle(ui.ctx(), id, Some(response.id));
    }
    if !enabled && open {
        kit_ui::popover_close(ui.ctx(), id, false);
    }
    if enabled && kit_ui::popover_is_open(ui.ctx(), id) {
        speed_popover(ui.ctx(), kit, current, id, AnchorRect::of(rect), acts);
    }
}

fn speed_popover(ctx: &egui::Context, kit: &Kit, current: Speed, id: Id, anchor: AnchorRect, acts: &mut Vec<Act>) {
    let config = PopoverConfig::new(id, anchor, "Playback speed")
        .align(PopoverAlign::End)
        .width(SPEED_POPOVER_WIDTH)
        .opener(kit_ui::popover_opener(ctx, id));
    let out = kit_ui::popover(ctx, kit, config, |ui, scope| {
        kit_ui::group(ui, kit, "Playback speed");
        ui.add_space(6.0);
        let gap = 6.0;
        let columns = 4usize;
        let cell_w = ((ui.available_width() - gap * (columns as f32 - 1.0)) / columns as f32).floor().max(48.0);
        let speeds: Vec<Speed> = Speed::all().collect();
        let mut first_selected = None;
        for row in speeds.chunks(columns) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for &speed in row {
                    let selected = speed == current;
                    let response = speed_preset_button(ui, kit, &speed.label(), selected, Vec2::new(cell_w, SPEED_BUTTON_HEIGHT));
                    if selected {
                        first_selected = Some(response.clone());
                    }
                    if response.clicked() {
                        if speed != current {
                            acts.push(Act::app(AppEvent::Playback(PlaybackEvent::Speed(speed))));
                        }
                        scope.close();
                    }
                }
            });
            ui.add_space(gap);
        }
        if let Some(selected) = first_selected {
            scope.autofocus(&selected);
        }
    });
    if out.closed {
        kit_ui::popover_close(ctx, id, false);
    }
}

fn speed_preset_button(ui: &mut Ui, kit: &Kit, label: &str, selected: bool, size: Vec2) -> egui::Response {
    let c = &kit.c;
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::Button, true, label);
        info.selected = selected.then_some(true);
        info
    });
    let radius = kit.radius(c.chip_radius);
    let fill = if selected {
        kit.ink(c.primary_band)
    } else if response.is_pointer_button_down_on() || response.hovered() || response.has_focus() {
        kit.ink(c.button_press_band)
    } else {
        kit.ink(c.button_hover_band)
    };
    ui.painter().rect_filled(rect, radius, fill);
    if response.has_focus() {
        ui.painter().rect_stroke(rect, radius, Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Outside);
    }
    let ink = if selected { kit.ink(c.primary_ink) } else { kit.ink(c.button_ink) };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), kit.font(c.button_font), ink);
    ui.painter().galley(egui::Align2::CENTER_CENTER.anchor_size(rect.center(), galley.size()).min, galley, ink);
    response
}

pub fn panel_overlays(ctx: &egui::Context, kit: &Kit, app: &App, panel: &Panel, unavailable: &BTreeMap<ViewRef, String>, acts: &mut Vec<Act>) {
    match panel {
        Panel::Closed => {}
        Panel::Picker { query, chosen } => catalogue_modal(ctx, kit, app, query, chosen.as_ref(), unavailable, acts),
        Panel::Naming { name } => naming_modal(ctx, kit, app, name, acts),
        Panel::ConfirmDiscard => confirm_modal(ctx, kit, "Discard your changes?", "The layout returns to how it was saved.", CONFIRM_DISCARD, acts),
        Panel::ConfirmReset => confirm_modal(ctx, kit, "Reset this layout?", "The page returns to its default widgets. Nothing is saved until you choose Done.", CONFIRM_RESET, acts),
    }
}

pub fn page_task_overlay(ctx: &egui::Context, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    match app.pages().task() {
        PageTask::Idle => {}
        PageTask::Renaming { label, .. } => rename_page_modal(ctx, kit, label, acts),
        PageTask::Deleting { page } => {
            let label = app.pages().document().page(page).map(|page| page.label.clone()).unwrap_or_default();
            confirm_modal(ctx, kit, &format!("Delete “{label}”?"), "Its widgets and layouts are removed.", CONFIRM_DELETE, acts);
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "frame overlay renders the open per-control popover or reset undo toast")]
pub fn frame_overlay(ctx: &egui::Context, kit: &Kit, app: &App, spots: &[Spot], grid: egui::Rect, chooser: &CountryChooser<'_>, icon_menu: Option<&IconMenu>, pointer: Option<egui::Pos2>, acts: &mut Vec<Act>) {
    match app.frames() {
        Frames::Resting { .. } => {}
        Frames::Open { placement, popover, .. } => {
            if let (Some(spot), Some(chosen)) = (spots.iter().find(|spot| spot.placement == *placement), app.pages().placement(*placement)) {
                widget_popover(ctx, kit, app, spot, chosen, *popover, chooser, acts);
            }
        }
        Frames::Undoable { placement, left, .. } => {
            undo_toast(ctx, kit, spots, grid, *placement, *left, acts);
        }
    }
    if let Some(menu) = icon_menu {
        icon_context_menu(ctx, kit, app, menu, acts);
    }
    if editing(app).is_none() && !matches!(app.frames(), Frames::Open { .. }) && icon_menu.is_none() && !kit_ui::any_popover_open(ctx) {
        header_tooltips(ctx, kit, app, spots, pointer);
    }
}

fn undo_toast(ctx: &egui::Context, kit: &Kit, spots: &[Spot], grid: egui::Rect, placement: PlacementId, left: f64, acts: &mut Vec<Act>) {
    let title = spots.iter().find(|spot| spot.placement == placement).map(|spot| spot.title.clone()).unwrap_or_default();
    let at = egui::pos2(grid.center().x, grid.bottom() - kit.c.button_height - kit.space(scene_style::SpaceRole::Xl));
    egui::Area::new(Id::new("undo toast")).order(Order::Foreground).pivot(egui::Align2::CENTER_TOP).fixed_pos(at).show(ctx, |ui| {
        kit_ui::overlay(ui, kit, kit_ui::overlay_plate(kit, SurfaceLevel::Overlay), |ui| {
            ui.horizontal(|ui| {
                ui.label(kit.text(format!("“{title}” was reset."), TypeRole::Body, kit.c.overlay_ink));
                let seconds = left.ceil().max(0.0) as u32;
                let undo = kit_ui::button(ui, kit, Kind::Primary, Size::Small, &format!("{UNDO} ({seconds})"));
                undo.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, UNDO));
                if undo.clicked() {
                    acts.push(frames(FramesEvent::Undo));
                }
            });
        });
    });
}

fn rename_page_modal(ctx: &egui::Context, kit: &Kit, label: &str, acts: &mut Vec<Act>) {
    kit_ui::modal(ctx, kit, "rename page", |ui| {
        kit_ui::heading(ui, kit, "Rename page");
        let mut text = label.to_owned();
        let response = kit_ui::field(ui, kit, &mut text, NAME, Id::new("page name"));
        if !response.has_focus() && !response.lost_focus() && ui.memory(|memory| memory.focused().is_none()) {
            response.request_focus();
        }
        if response.changed() {
            acts.push(pages(PagesEvent::Name(text)));
        }
        let entered = response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        ui.horizontal(|ui| {
            if kit_ui::button(ui, kit, Kind::Primary, Size::Regular, SAVE).clicked() || entered {
                acts.push(pages(PagesEvent::Confirm));
            }
            if kit_ui::button(ui, kit, Kind::Secondary, Size::Regular, CANCEL).clicked() {
                acts.push(pages(PagesEvent::Back));
            }
        });
    });
    if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
        acts.push(pages(PagesEvent::Back));
    }
}

fn confirm_modal(ctx: &egui::Context, kit: &Kit, title: &str, detail: &str, act: &str, acts: &mut Vec<Act>) {
    kit_ui::modal(ctx, kit, title, |ui| {
        kit_ui::heading(ui, kit, title);
        ui.label(kit.text(detail, TypeRole::Body, kit.c.overlay_quiet_ink));
        ui.horizontal(|ui| {
            if kit_ui::button(ui, kit, Kind::Danger, Size::Regular, act).clicked() {
                acts.push(pages(PagesEvent::Confirm));
            }
            if kit_ui::button(ui, kit, Kind::Secondary, Size::Regular, CANCEL).clicked() {
                acts.push(pages(PagesEvent::Back));
            }
        });
    });
    if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
        acts.push(pages(PagesEvent::Back));
    }
}

fn naming_modal(ctx: &egui::Context, kit: &Kit, app: &App, name: &str, acts: &mut Vec<Act>) {
    let current = app.pages().document().shown().layout().name.clone();
    kit_ui::modal(ctx, kit, "save layout", |ui| {
        kit_ui::heading(ui, kit, "Save layout");
        let mut text = name.to_owned();
        let response = kit_ui::field(ui, kit, &mut text, NAME, Id::new("layout name"));
        if response.changed() {
            acts.push(pages(PagesEvent::Name(text)));
        }
        ui.horizontal_wrapped(|ui| {
            if kit_ui::button(ui, kit, Kind::Primary, Size::Regular, SAVE_NEW).clicked() {
                acts.push(pages(PagesEvent::Save(SaveAs::New)));
            }
            if kit_ui::button(ui, kit, Kind::Secondary, Size::Regular, &format!("Update “{current}”")).clicked() {
                acts.push(pages(PagesEvent::Save(SaveAs::Update)));
            }
            if kit_ui::button(ui, kit, Kind::Quiet, Size::Regular, CONFIRM_DISCARD).clicked() {
                acts.push(pages(PagesEvent::Discard));
            }
            if kit_ui::button(ui, kit, Kind::Quiet, Size::Regular, CANCEL).clicked() {
                acts.push(pages(PagesEvent::Back));
            }
        });
    });
    if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
        acts.push(pages(PagesEvent::Back));
    }
}

fn catalogue_modal(ctx: &egui::Context, kit: &Kit, app: &App, query: &str, chosen: Option<&ViewRef>, unavailable: &BTreeMap<ViewRef, String>, acts: &mut Vec<Act>) {
    let viewport = ctx.content_rect();
    let width = CATALOGUE_MAX_WIDTH.min((viewport.width() - 48.0).max(320.0));
    let height = CATALOGUE_MAX_HEIGHT.min((viewport.height() - 48.0).max(280.0));
    let filter_key = Id::new("catalogue filter");
    let mut filter = ctx.data(|data| data.get_temp::<CatalogueFilter>(filter_key)).unwrap_or(CatalogueFilter::All);
    let search_id = Id::new("picker query");
    let opened_key = Id::new("catalogue open frame");
    let frame_nr = ctx.cumulative_frame_nr();
    let last_frame = ctx.data(|data| data.get_temp::<u64>(opened_key)).unwrap_or(0);
    let just_opened = last_frame.saturating_add(1) < frame_nr;
    ctx.data_mut(|data| data.insert_temp(opened_key, frame_nr));
    if just_opened {
        filter = CatalogueFilter::All;
    }

    let placed_views: Vec<&ViewRef> = match editing(app) {
        Some((draft, _)) => draft.iter().map(|p| &p.view).collect(),
        None => app.pages().document().shown().layout().placements.iter().map(|p| &p.view).collect(),
    };
    let placed_count = |view: &ViewRef| placed_views.iter().filter(|placed| **placed == view).count();
    let catalogue = app.pages().catalogue();
    let all_groups = picker_groups(catalogue, "");
    let filtered_groups = picker_groups(catalogue, query);
    let total_matching: usize = filtered_groups.iter().map(|(_, entries)| entries.len()).sum();
    let on_page_matching: usize = filtered_groups.iter().flat_map(|(_, entries)| entries.iter()).filter(|entry| placed_count(&entry.view) > 0).count();
    let visible: Vec<&ViewEntry> = filtered_groups
        .iter()
        .flat_map(|(group, entries)| match &filter {
            CatalogueFilter::All => entries.clone(),
            CatalogueFilter::OnPage => entries.iter().copied().filter(|entry| placed_count(&entry.view) > 0).collect(),
            CatalogueFilter::Category(cat) if cat == group => entries.clone(),
            CatalogueFilter::Category(_) => Vec::new(),
        })
        .collect();
    let selected_entry = chosen
        .and_then(|view| visible.iter().copied().find(|entry| &entry.view == view))
        .or_else(|| visible.first().copied());

    let mut close_now = false;
    let mut clear_query = false;
    let search_focused = ctx.memory(|memory| memory.has_focus(search_id));
    if !search_focused && ctx.input(|input| input.key_pressed(egui::Key::Slash) && !input.modifiers.ctrl && !input.modifiers.alt) {
        ctx.memory_mut(|memory| memory.request_focus(search_id));
    }
    if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
        if !query.is_empty() {
            clear_query = true;
        } else {
            close_now = true;
        }
    }

    kit_ui::modal_window(ctx, kit, "picker", "Add widgets", Vec2::new(width, height), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::Frame::new().inner_margin(egui::Margin { left: 18, right: 12, top: 12, bottom: 0 }).show(ui, |ui| {
            let head = kit_ui::popover_heading(ui, kit, "Add widgets", PopoverHeadingActions { reset: None, delete: None, close: CLOSE_PICKER });
            if head.close {
                close_now = true;
            }
        });
        egui::Frame::new().inner_margin(egui::Margin { left: 16, right: 16, top: 4, bottom: 12 }).show(ui, |ui| {
            let mut text = query.to_owned();
            let placeholder = if total_matching == 1 { "Search 1 widget".to_owned() } else { format!("Search {total_matching} widgets") };
            let resp = catalogue_search_bar(ui, kit, &mut text, &placeholder, search_id);
            if just_opened {
                resp.request_focus();
            }
            if resp.changed() {
                if !matches!(filter, CatalogueFilter::OnPage) {
                    filter = CatalogueFilter::All;
                }
                acts.push(pages(PagesEvent::Query(text)));
            }
        });

        let show_details = viewport.width() > CATALOGUE_HIDE_DETAILS_BELOW;
        let details_w = if show_details { (width * 0.36).clamp(CATALOGUE_DETAILS_MIN, CATALOGUE_DETAILS_MAX) } else { 0.0 };
        let body_h = ui.available_height().max(120.0);
        let cards_w = (ui.available_width() - CATALOGUE_RAIL_WIDTH - details_w).max(120.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(Vec2::new(CATALOGUE_RAIL_WIDTH, body_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                let rail_rect = ui.max_rect();
                egui::ScrollArea::vertical().id_salt("catalogue rail").max_height(body_h).show(ui, |ui| {
                    egui::Frame::new().inner_margin(egui::Margin { left: 8, right: 8, top: 0, bottom: 12 }).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        if catalogue_rail_row(ui, kit, Icon::Grid, "All widgets", total_matching, filter == CatalogueFilter::All, true).clicked() {
                            filter = CatalogueFilter::All;
                        }
                        if catalogue_rail_row(ui, kit, Icon::Check, "On this page", on_page_matching, filter == CatalogueFilter::OnPage, true).clicked() {
                            filter = CatalogueFilter::OnPage;
                        }
                        kit_ui::menu_separator(ui, kit);
                        for (group, _) in &all_groups {
                            let count = filtered_groups.iter().find(|(g, _)| g == group).map_or(0, |(_, list)| list.len());
                            let active = matches!(&filter, CatalogueFilter::Category(cat) if cat == group);
                            let icon = crate::catalogue::category_icon(group);
                            if catalogue_rail_row(ui, kit, icon, group, count, active, count > 0).clicked() {
                                filter = CatalogueFilter::Category((*group).to_owned());
                            }
                        }
                    });
                });
                ui.painter().line_segment([egui::pos2(rail_rect.right(), rail_rect.top()), egui::pos2(rail_rect.right(), rail_rect.bottom())], Stroke::new(kit.c.control_stroke, kit.ink(kit.c.divider_line)));
            });

            ui.allocate_ui_with_layout(Vec2::new(cards_w, body_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                egui::ScrollArea::vertical().id_salt("catalogue cards").max_height(body_h).show(ui, |ui| {
                    egui::Frame::new().inner_margin(egui::Margin { left: 10, right: 10, top: 0, bottom: 10 }).show(ui, |ui| {
                        if visible.is_empty() {
                            ui.add_space(36.0);
                            ui.vertical_centered(|ui| {
                                let empty = if !query.trim().is_empty() {
                                    format!("No widgets match “{}”.", query.trim())
                                } else if filter == CatalogueFilter::OnPage {
                                    "No widgets on this page yet.".to_owned()
                                } else {
                                    "No widgets in this category.".to_owned()
                                };
                                ui.label(kit.text(empty, TypeRole::Body, kit.c.overlay_quiet_ink));
                            });
                            return;
                        }
                        let avail = ui.available_width().max(CATALOGUE_CARD_MIN_WIDTH);
                        let cols = ((avail + CATALOGUE_CARD_GAP) / (CATALOGUE_CARD_MIN_WIDTH + CATALOGUE_CARD_GAP)).floor().max(1.0) as usize;
                        let card_w = ((avail - CATALOGUE_CARD_GAP * (cols as f32 - 1.0)) / cols as f32).floor().max(CATALOGUE_CARD_MIN_WIDTH);
                        ui.spacing_mut().item_spacing.y = CATALOGUE_CARD_GAP;
                        for row_entries in visible.chunks(cols) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = CATALOGUE_CARD_GAP;
                                for entry in row_entries {
                                    let why = unavailable.get(&entry.view).map(String::as_str);
                                    let is_selected = selected_entry.is_some_and(|sel| sel.view == entry.view);
                                    let count = placed_count(&entry.view);
                                    let (picked, added) = catalogue_card(ui, kit, entry, count, is_selected, why, Vec2::new(card_w, CATALOGUE_CARD_HEIGHT));
                                    if picked {
                                        acts.push(pages(PagesEvent::Pick(entry.view.clone())));
                                    }
                                    if added && why.is_none() {
                                        acts.push(pages(PagesEvent::Add(entry.view.clone())));
                                    }
                                }
                            });
                        }
                    });
                });
            });

            if show_details {
                ui.allocate_ui_with_layout(Vec2::new(details_w, body_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                    let det_rect = ui.max_rect();
                    ui.painter().line_segment([egui::pos2(det_rect.left(), det_rect.top()), egui::pos2(det_rect.left(), det_rect.bottom())], Stroke::new(kit.c.control_stroke, kit.ink(kit.c.divider_line)));
                    egui::Frame::new().inner_margin(egui::Margin { left: 16, right: 16, top: 0, bottom: 16 }).show(ui, |ui| {
                        catalogue_details(ui, kit, selected_entry, unavailable, acts);
                    });
                });
            }
        });
    });

    ctx.data_mut(|data| data.insert_temp(filter_key, filter));
    if clear_query {
        acts.push(pages(PagesEvent::Query(String::new())));
    } else if close_now {
        ctx.data_mut(|data| data.remove::<u64>(opened_key));
        acts.push(pages(PagesEvent::Back));
    }
}

fn catalogue_search_bar(ui: &mut Ui, kit: &Kit, text: &mut String, placeholder: &str, id: Id) -> egui::Response {
    let c = &kit.c;
    let width = ui.available_width();
    let height = 36.0;
    let focused = ui.memory(|memory| memory.has_focus(id));
    let frame = egui::Frame::new()
        .fill(kit.ink(c.row_hover_band))
        .corner_radius(kit.radius(c.control_radius))
        .stroke(if focused { Stroke::new(c.control_stroke, kit.ink(c.guide_line)) } else { Stroke::NONE })
        .inner_margin(egui::Margin { left: 12, right: 8, top: 0, bottom: 0 });
    frame
        .show(ui, |ui| {
            ui.set_min_size(Vec2::new((width - 20.0).max(80.0), height));
            ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), height), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (kbd_rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                ui.painter().rect_stroke(kbd_rect, kit.radius(scene_style::RadiusRole::Mark), Stroke::new(c.control_stroke, kit.ink(c.divider_line)), StrokeKind::Inside);
                let slash = ui.painter().layout_no_wrap("/".to_owned(), kit.font(TypeRole::Micro), kit.ink(c.overlay_quiet_ink));
                ui.painter().galley(egui::Align2::CENTER_CENTER.anchor_size(kbd_rect.center(), slash.size()).min, slash, kit.ink(c.overlay_quiet_ink));
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    icons::draw(ui, 16.0, Icon::Search, kit.ink(c.overlay_quiet_ink));
                    let response = ui.add(
                        egui::TextEdit::singleline(text)
                            .id(id)
                            .frame(egui::Frame::NONE)
                            .hint_text(kit.text(placeholder, TypeRole::Body, c.overlay_quiet_ink))
                            .font(kit.font(TypeRole::Body))
                            .vertical_align(egui::Align::Center)
                            .desired_width(ui.available_width()),
                    );
                    response.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, FIND_VIEW));
                    response
                })
                .inner
            })
            .inner
        })
        .inner
}

fn catalogue_rail_row(ui: &mut Ui, kit: &Kit, icon: Icon, label: &str, count: usize, active: bool, enabled: bool) -> egui::Response {
    let c = &kit.c;
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 32.0), if enabled { Sense::click() } else { Sense::hover() });
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::Button, enabled, label);
        info.selected = active.then_some(true);
        info
    });
    let radius = kit.radius(c.chip_radius);
    let fill = if active {
        kit.ink(c.row_selected_band)
    } else if enabled && (response.hovered() || response.has_focus()) {
        kit.ink(c.row_hover_band)
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, radius, fill);
    }
    if enabled && response.has_focus() {
        ui.painter().rect_stroke(rect, radius, Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Inside);
    }
    let alpha = if enabled { 1.0 } else { c.disabled_opacity };
    let text_ink = if active || (enabled && response.hovered()) { kit.ink(c.overlay_ink) } else { kit.ink(c.overlay_quiet_ink) }.gamma_multiply(alpha);
    let icon_ink = if active { kit.ink(c.primary_band) } else { kit.ink(c.overlay_quiet_ink) }.gamma_multiply(alpha);
    let icon_rect = egui::Rect::from_center_size(egui::pos2(rect.left() + 19.0, rect.center().y), Vec2::splat(16.0));
    icons::paint(ui.painter(), icon_rect, icon, icon_ink);
    let count_str = count.to_string();
    let count_ink = kit.ink(c.overlay_quiet_ink).gamma_multiply(alpha);
    let count_galley = ui.painter().layout_no_wrap(count_str, kit.font(TypeRole::Label), count_ink);
    let count_x = rect.right() - 10.0 - count_galley.size().x;
    ui.painter().galley(egui::pos2(count_x, rect.center().y - count_galley.size().y * 0.5), count_galley, count_ink);
    let label_max = (count_x - (icon_rect.right() + 9.0) - 6.0).max(24.0);
    let label_galley = ui.painter().layout(label.to_owned(), kit.font(TypeRole::Ui), text_ink, label_max);
    ui.painter().galley(egui::pos2(icon_rect.right() + 9.0, rect.center().y - label_galley.size().y * 0.5), label_galley, text_ink);
    response
}

fn catalogue_card(ui: &mut Ui, kit: &Kit, entry: &ViewEntry, placed: usize, selected: bool, unavailable: Option<&str>, size: Vec2) -> (bool, bool) {
    let c = &kit.c;
    let enabled = unavailable.is_none();
    let (rect, response) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let accessible = match unavailable {
        Some(_) => format!("{} · {NOT_AVAILABLE}", view_name(entry)),
        None => view_name(entry),
    };
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::Button, enabled, accessible.as_str());
        info.selected = selected.then_some(true);
        info
    });
    let hovered = response.hovered();
    let radius = kit.radius(c.control_radius);
    let fill = if hovered && enabled { kit.ink(c.button_hover_band) } else { kit.ink(c.row_hover_band) };
    ui.painter().rect_filled(rect, radius, fill);
    let border = if selected {
        Stroke::new(c.guide_stroke, kit.ink(c.guide_line))
    } else {
        Stroke::new(c.control_stroke, kit.ink(c.divider_line))
    };
    ui.painter().rect_stroke(rect, radius, border, StrokeKind::Inside);
    if response.has_focus() {
        ui.painter().rect_stroke(rect, radius, Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Inside);
    }

    let alpha = if enabled { 1.0 } else { c.disabled_opacity };
    let tile_rect = egui::Rect::from_center_size(egui::pos2(rect.center().x, rect.top() + 29.0), Vec2::splat(34.0));
    ui.painter().rect_filled(tile_rect, kit.radius(c.chip_radius), kit.ink(c.row_selected_band).gamma_multiply(alpha));
    let icon_rect = egui::Rect::from_center_size(tile_rect.center(), Vec2::splat(19.0));
    let icon = crate::catalogue::icon(&entry.view);
    icons::paint(ui.painter(), icon_rect, icon, kit.ink(c.primary_band).gamma_multiply(alpha));

    let label = view_name(entry);
    let title_ink = kit.ink(c.overlay_ink).gamma_multiply(alpha);
    let mut job = egui::text::LayoutJob::single_section(label, crate::style::text_format(&kit.tokens, TypeRole::LabelStrong, title_ink));
    job.wrap.max_width = (rect.width() - 10.0).max(20.0);
    job.wrap.max_rows = 2;
    job.wrap.overflow_character = Some('…');
    job.halign = egui::Align::Center;
    let title_galley = ui.painter().layout_job(job);
    let title_h = title_galley.size().y;
    let title_y = tile_rect.bottom() + 6.0;
    ui.painter().galley(egui::pos2(rect.center().x, title_y), title_galley, title_ink);

    let sub_y = title_y + title_h + 2.0;
    if let Some(why) = unavailable {
        let note_ink = kit.ink(c.overlay_quiet_ink);
        let note = ui.painter().layout_no_wrap(NOT_AVAILABLE.to_owned(), kit.font(TypeRole::Micro), note_ink);
        ui.painter().galley(egui::pos2(rect.center().x - note.size().x * 0.5, sub_y), note, note_ink);
        kit_ui::on_hover_tooltip(response.clone(), kit, why, false);
    } else if placed > 0 {
        let placed_text = if placed > 1 { format!("On page ×{placed}") } else { "On page".to_owned() };
        let note_ink = kit.ink(c.positive_ink);
        let note = ui.painter().layout_no_wrap(placed_text, kit.font(TypeRole::Micro), note_ink);
        ui.painter().galley(egui::pos2(rect.center().x - note.size().x * 0.5, sub_y), note, note_ink);
    }

    let mut quick_added = false;
    if enabled && (hovered || selected) {
        let add_rect = egui::Rect::from_min_size(egui::pos2(rect.right() - 24.0, rect.top() + 2.0), Vec2::splat(22.0));
        let add_resp = ui.interact(add_rect, response.id.with("quick add"), Sense::click());
        add_resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("Add {}", entry.title)));
        if add_resp.hovered() {
            ui.painter().rect_filled(add_rect, kit.radius(c.chip_radius), kit.ink(c.button_press_band));
        }
        let plus_ink = if add_resp.hovered() { kit.ink(c.overlay_ink) } else { kit.ink(c.overlay_quiet_ink) };
        icons::paint(ui.painter(), egui::Rect::from_center_size(add_rect.center(), Vec2::splat(13.0)), Icon::Plus, plus_ink);
        if add_resp.clicked() {
            quick_added = true;
        }
    }

    let picked = enabled && response.clicked();
    let added = enabled && (quick_added || response.double_clicked() || (response.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter))));
    (picked, added)
}

fn catalogue_details(ui: &mut Ui, kit: &Kit, entry: Option<&ViewEntry>, unavailable: &BTreeMap<ViewRef, String>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let Some(entry) = entry else {
        ui.centered_and_justified(|ui| {
            ui.label(kit.text("Choose a widget to see it here.", TypeRole::Body, c.overlay_quiet_ink));
        });
        return;
    };
    let why = unavailable.get(&entry.view);
    let icon = crate::catalogue::icon(&entry.view);
    let avail_w = ui.available_width();
    let preview_h = 180.0_f32.min((ui.available_height() - 180.0).max(96.0));
    let (preview_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, preview_h), Sense::hover());
    ui.painter().rect_filled(preview_rect, kit.radius(c.control_radius), kit.ink(c.row_hover_band));
    ui.painter().rect_stroke(preview_rect, kit.radius(c.control_radius), Stroke::new(c.control_stroke, kit.ink(c.divider_line)), StrokeKind::Inside);
    let big_icon = egui::Rect::from_center_size(egui::pos2(preview_rect.center().x, preview_rect.center().y - 12.0), Vec2::splat(28.0));
    icons::paint(ui.painter(), big_icon, icon, kit.ink(c.overlay_quiet_ink));
    let preview_note = ui.painter().layout_no_wrap(view_name(entry), kit.font(TypeRole::Label), kit.ink(c.overlay_quiet_ink));
    ui.painter().galley(egui::pos2(preview_rect.center().x - preview_note.size().x * 0.5, big_icon.bottom() + 8.0), preview_note, kit.ink(c.overlay_quiet_ink));

    ui.add_space(14.0);
    kit_ui::heading(ui, kit, &entry.title);
    ui.add_space(6.0);
    let scope_tag = if entry.times.contains(&TimeKind::Range) { "Over time" } else { "One moment" };
    let country_tag = if entry.options.iter().any(|opt| opt.kind == OptionKind::Countries) {
        Some("Several countries")
    } else if entry.options.iter().any(|opt| opt.kind == OptionKind::Country) {
        Some("One country")
    } else {
        None
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(6.0);
        detail_tag(ui, kit, &entry.category, true);
        detail_tag(ui, kit, scope_tag, false);
        if let Some(tag) = country_tag {
            detail_tag(ui, kit, tag, false);
        }
        if let Some(view) = crate::catalogue::find(&entry.view).filter(|v| !v.label.is_empty()) {
            detail_tag(ui, kit, view.label, false);
        }
    });
    if let Some(why) = why {
        ui.add_space(10.0);
        ui.add(egui::Label::new(kit.text(why, TypeRole::Label, c.negative_ink)).wrap());
    }
    let remaining = (ui.available_height() - 36.0).max(12.0);
    ui.add_space(remaining);
    let can = why.is_none();
    let (btn_rect, btn_resp) = ui.allocate_exact_size(Vec2::new(avail_w, 36.0), if can { Sense::click() } else { Sense::hover() });
    btn_resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, can, ADD));
    let alpha = if can { 1.0 } else { c.disabled_opacity };
    let radius = kit.radius(c.chip_radius);
    ui.painter().rect_filled(btn_rect, radius, kit.ink(c.primary_band).gamma_multiply(alpha));
    if btn_resp.has_focus() {
        ui.painter().rect_stroke(btn_rect, radius, Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Outside);
    }
    let ink = kit.ink(c.primary_ink).gamma_multiply(alpha);
    let text_galley = ui.painter().layout_no_wrap("Add to page".to_owned(), kit.font(c.button_font), ink);
    let total_w = 14.0 + 6.0 + text_galley.size().x;
    let start_x = btn_rect.center().x - total_w * 0.5;
    icons::paint(ui.painter(), egui::Rect::from_center_size(egui::pos2(start_x + 7.0, btn_rect.center().y), Vec2::splat(14.0)), Icon::Plus, ink);
    ui.painter().galley(egui::pos2(start_x + 20.0, btn_rect.center().y - text_galley.size().y * 0.5), text_galley, ink);
    if can && btn_resp.clicked() {
        acts.push(pages(PagesEvent::Add(entry.view.clone())));
    }
}

fn detail_tag(ui: &mut Ui, kit: &Kit, text: &str, dot: bool) {
    let c = &kit.c;
    let galley = ui.painter().layout_no_wrap(text.to_owned(), kit.font(TypeRole::Label), kit.ink(c.overlay_quiet_ink));
    let w = (18.0 + galley.size().x + if dot { 13.0 } else { 0.0 }).ceil();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 22.0), Sense::hover());
    ui.painter().rect_filled(rect, kit.radius(c.round_radius), kit.ink(c.row_hover_band));
    let mut x = rect.left() + 9.0;
    if dot {
        let dot_rect = egui::Rect::from_center_size(egui::pos2(x + 3.5, rect.center().y), Vec2::splat(7.0));
        ui.painter().rect_filled(dot_rect, CornerRadius::same(2), kit.ink(c.primary_band));
        x += 13.0;
    }
    ui.painter().galley(egui::pos2(x, rect.center().y - galley.size().y * 0.5), galley, kit.ink(c.overlay_quiet_ink));
}

fn control_anchor(spot: &Spot, popover: Popover, bar: f32) -> AnchorRect {
    let fallback = egui::Rect::from_min_size(egui::pos2(spot.rect.right() - 34.0, spot.rect.top() + (bar - 28.0) * 0.5), Vec2::splat(28.0));
    let rect = match popover {
        Popover::Settings => spot.controls.menu,
        Popover::Countries => spot.controls.country.or(spot.controls.menu),
        Popover::Time => spot.controls.time.or(spot.controls.menu),
        Popover::View => spot.controls.view_menu.or(spot.controls.menu),
    }
    .unwrap_or(fallback);
    AnchorRect::of(rect)
}

#[expect(clippy::too_many_arguments, reason = "per-control widget popover renders one placement anchored to its header control")]
fn widget_popover(ctx: &egui::Context, kit: &Kit, app: &App, spot: &Spot, placement: &Placement, popover: Popover, chooser: &CountryChooser<'_>, acts: &mut Vec<Act>) {
    let id = placement.id;
    let shown = app.pages().catalogue().view(&placement.view);
    let has_rows = shown.is_some_and(|entry| entry.options.iter().any(|option| matches!(option.kind, OptionKind::Row { .. } | OptionKind::Rows { .. })));
    let label_kind = if popover == Popover::Countries && has_rows { CHOICES } else { popover_name(popover) };
    let accessible_label = format!("{} · {label_kind}", spot.title);
    let anchor = control_anchor(spot, popover, kit.bar);
    let pop_id = Id::new(("widget popover", id.0, popover as u8));
    let config = match popover {
        Popover::Settings => PopoverConfig::new(pop_id, anchor, &accessible_label).align(PopoverAlign::End).width(WIDGET_SETTINGS_WIDTH),
        Popover::View => PopoverConfig::new(pop_id, anchor, &accessible_label).align(PopoverAlign::End).width(WIDGET_VIEW_WIDTH).padding(Vec2::splat(4.0)),
        Popover::Countries => PopoverConfig::new(pop_id, anchor, &accessible_label).align(PopoverAlign::End).width(WIDGET_COUNTRIES_WIDTH),
        Popover::Time => PopoverConfig::new(pop_id, anchor, &accessible_label).align(PopoverAlign::End).width(WIDGET_TIME_WIDTH),
    };
    let out = kit_ui::popover(ctx, kit, config, |ui, scope| {
        let Some(entry) = shown else {
            let head = kit_ui::popover_heading(ui, kit, popover_name(popover), PopoverHeadingActions { reset: None, delete: editing(app).is_some().then_some(REMOVE), close: CLOSE });
            if head.delete {
                acts.push(pages(PagesEvent::Remove(id)));
                scope.close();
            } else if head.close {
                scope.close();
            }
            ui.label(kit.text(app_state::layout::not_installed(&placement.view.kind), TypeRole::Body, kit.c.overlay_quiet_ink));
            return;
        };
        let set = |change: Change| frames(FramesEvent::Set(id, change));
        match popover {
            Popover::Settings => settings(ui, kit, app, placement, entry, chooser, scope, acts, &set),
            Popover::View => view_menu(ui, kit, placement, scope, acts, &set),
            Popover::Countries => countries(ui, kit, placement, entry, chooser, scope, acts, &set),
            Popover::Time => time(ui, kit, app, placement, entry, scope, acts, &set),
        }
    });
    if popover != Popover::Settings && ctx.input(|input| input.key_pressed(egui::Key::F10) && input.modifiers.shift) {
        acts.push(frames(FramesEvent::Open(id, Popover::Settings)));
    } else if out.closed {
        acts.push(frames(FramesEvent::Close));
    }
}

fn icon_context_menu(ctx: &egui::Context, kit: &Kit, app: &App, menu: &IconMenu, acts: &mut Vec<Act>) {
    let mut items = vec![
        MenuItem::new("Change icon").icon(Icon::Image).disabled(true).hint(ICON_CUSTOM_NOT_BUILT),
        MenuItem::new("Change icon colour").icon(Icon::Palette).disabled(true).hint(ICON_CUSTOM_NOT_BUILT),
        MenuItem::new("Widget settings").icon(Icon::Settings),
    ];
    let can_remove = editing(app).is_some();
    if can_remove {
        items.push(MenuItem::new(REMOVE).icon(Icon::Trash).danger(true));
    }
    let out = kit_ui::context_menu(ctx, kit, Id::new(("widget icon menu", menu.placement.0)), AnchorRect::at(menu.anchor), &format!("{} icon", menu.title), &items);
    if let Some(chosen) = out.chosen {
        match chosen {
            2 => acts.push(frames(FramesEvent::Open(menu.placement, Popover::Settings))),
            3 if can_remove => acts.push(pages(PagesEvent::Remove(menu.placement))),
            _ => {}
        }
    }
    if out.closed {
        acts.push(Act::CloseIconMenu);
    }
}

fn header_tooltips(ctx: &egui::Context, kit: &Kit, app: &App, spots: &[Spot], pointer: Option<egui::Pos2>) {
    let Some(pointer) = pointer.or_else(|| ctx.pointer_hover_pos()) else { return };
    for spot in spots {
        if let Some(rect) = spot.controls.time.filter(|rect| rect.contains(pointer)) {
            let text = time_tooltip_text(app, spot);
            kit_ui::text_tooltip(ctx, kit, Id::new(("header tip", spot.placement.0, "time")), &text, rect, false);
            return;
        }
        if let Some(rect) = spot.controls.menu.filter(|rect| rect.contains(pointer)) {
            kit_ui::text_tooltip(ctx, kit, Id::new(("header tip", spot.placement.0, "menu")), "Widget settings", rect, false);
            return;
        }
        if let Some(rect) = spot.controls.country.filter(|rect| rect.contains(pointer))
            && let Some(label) = &spot.controls.country_label
        {
            kit_ui::text_tooltip(ctx, kit, Id::new(("header tip", spot.placement.0, "country")), label, rect, false);
            return;
        }
        if let Some(rect) = spot.controls.view_menu.filter(|rect| rect.contains(pointer)) {
            let label = spot.controls.view_label.as_deref().unwrap_or("Switch view");
            kit_ui::text_tooltip(ctx, kit, Id::new(("header tip", spot.placement.0, "view")), label, rect, false);
            return;
        }
    }
}

fn time_tooltip_text(app: &App, spot: &Spot) -> String {
    let mode = app.pages().placement(spot.placement).map(|p| p.time);
    let extent = app.playback().extent();
    match mode {
        Some(TimeMode::Follow) => match app.sample() {
            Some(sample) => format!("Live · {}", widget_core::date::format_date_time(sample.hour())),
            None => "Live · follows playback".to_owned(),
        },
        Some(TimeMode::Campaign) => match extent {
            Some(ext) => format!("Whole campaign · {}", widget_core::date::format_date_range(ext.first, ext.last)),
            None => "Whole campaign".to_owned(),
        },
        Some(TimeMode::Pin(hour)) => match extent {
            Some(ext) if (ext.first..=ext.last).contains(&hour) => format!("Pinned · {}", widget_core::date::format_date_time(hour)),
            _ => dashboard_engine::PINNED_OUTSIDE.to_owned(),
        },
        Some(TimeMode::Range { from, to }) => format!("{} – {}", widget_core::date::format_date_time(from), widget_core::date::format_date_time(to)),
        None => spot.controls.time_label.clone().unwrap_or_else(|| "Time".to_owned()),
    }
}

fn view_menu(ui: &mut Ui, kit: &Kit, placement: &Placement, scope: &mut PopoverScope, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    ui.spacing_mut().item_spacing.y = 2.0;
    let mut enabled_ids = Vec::new();
    let mut focus_target = None;
    for (other, label) in own_views(&placement.view.kind) {
        let checked = other == placement.view;
        let response = kit_ui::menu_row(ui, kit, &MenuItem::new(&label).checked(checked).reserve_icon_slot(false));
        enabled_ids.push(response.id);
        if focus_target.is_none() || checked {
            focus_target = Some(response.clone());
        }
        if response.clicked() {
            if other != placement.view {
                acts.push(set(Change::View(other)));
            }
            scope.close();
        }
    }
    if let Some(target) = focus_target {
        scope.autofocus(&target);
    }
    kit_ui::menu_keys(ui.ctx(), &enabled_ids);
}

#[expect(clippy::too_many_arguments, reason = "settings popover summarises country choices and writes placement changes")]
fn settings(ui: &mut Ui, kit: &Kit, app: &App, placement: &Placement, entry: &ViewEntry, chooser: &CountryChooser<'_>, scope: &mut PopoverScope, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    let c = &kit.c;
    let id = placement.id;
    let head = kit_ui::popover_heading(
        ui,
        kit,
        "Widget settings",
        PopoverHeadingActions {
            reset: Some(RESET_WIDGET),
            delete: editing(app).is_some().then_some(REMOVE),
            close: CLOSE,
        },
    );
    if head.reset {
        acts.push(Act::app(AppEvent::ResetWidget(id)));
    }
    if head.delete {
        acts.push(pages(PagesEvent::Remove(id)));
        scope.close();
    }
    if head.close {
        scope.close();
    }
    kit_ui::group(ui, kit, TITLE);
    let field_id = Id::new(("title", id.0));
    let mut title = drafted(ui, field_id, placement.title.clone().unwrap_or_default());
    let field = kit_ui::field(ui, kit, &mut title, TITLE, field_id);
    keep(ui, field_id, &title);
    let given = (!title.trim().is_empty()).then(|| title.trim().to_owned());
    if field.lost_focus() && given != placement.title {
        acts.push(set(Change::Title(given)));
    }
    let views = own_views(&placement.view.kind);
    if views.len() > 1 {
        ui.add_space(6.0);
        if views.len() <= 3 {
            ui.horizontal(|ui| {
                kit_ui::group(ui, kit, "View");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    kit_ui::tabs(ui, kit, |ui| {
                        for (other, label) in &views {
                            if kit_ui::tab(ui, kit, *other == placement.view, label).clicked() && *other != placement.view {
                                acts.push(set(Change::View(other.clone())));
                            }
                        }
                    });
                });
            });
        } else {
            kit_ui::group(ui, kit, "View");
            kit.track().show(ui, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                ui.spacing_mut().item_spacing = Vec2::splat(kit.c.tab_gap);
                ui.horizontal_wrapped(|ui| {
                    for (other, label) in &views {
                        if kit_ui::tab(ui, kit, *other == placement.view, label).clicked() && *other != placement.view {
                            acts.push(set(Change::View(other.clone())));
                        }
                    }
                });
            });
        }
    }
    for option in &entry.options {
        ui.add_space(4.0);
        match option.kind {
            OptionKind::Country | OptionKind::Countries => {
                kit_ui::group(ui, kit, &option.label);
                let label_of = |tag: &str| chooser.list.iter().find(|country| country.tag == tag).map(crate::header::Country::label).unwrap_or_else(|| tag.to_owned());
                let summary = match placement.options.get(&option.name) {
                    Some(OptionValue::Country(Some(tag))) => label_of(tag),
                    Some(OptionValue::Countries(tags)) if !tags.is_empty() => tags.iter().map(|tag| label_of(tag)).collect::<Vec<_>>().join(", "),
                    _ if option.kind == OptionKind::Country && option.name == app_state::layout::COUNTRY_OPTION => FOLLOW_HEADER.to_owned(),
                    _ => "None".to_owned(),
                };
                let action = if option.kind == OptionKind::Country { CHANGE_COUNTRY } else { CHANGE_COUNTRIES };
                ui.horizontal_wrapped(|ui| {
                    ui.label(kit.text(summary, TypeRole::Body, c.overlay_quiet_ink));
                    if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, action).clicked() {
                        acts.push(frames(FramesEvent::Open(id, Popover::Countries)));
                    }
                });
            }
            OptionKind::Row { unset } | OptionKind::Rows { unset } => {
                kit_ui::group(ui, kit, &option.label);
                let listed = chooser.listed(id, &option.name).and_then(|listed| listed.as_ref().ok());
                let label_of = |key: &str| listed.and_then(|rows| rows.iter().find(|row| row.key == key)).map_or_else(|| key.to_owned(), |row| row.label.clone());
                let summary = match placement.options.get(&option.name) {
                    Some(OptionValue::Row(Some(key))) => label_of(key),
                    Some(OptionValue::Rows(keys)) if !keys.is_empty() => keys.iter().map(|key| label_of(key)).collect::<Vec<_>>().join(", "),
                    _ => unset_summary(unset, &option.label),
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(kit.text(summary, TypeRole::Body, c.overlay_quiet_ink));
                    if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, &format!("Change {}…", option.label.to_lowercase())).clicked() {
                        acts.push(frames(FramesEvent::Open(id, Popover::Countries)));
                    }
                });
            }
            _ => {
                if let Some(value) = option_control(ui, kit, option, placement.options.get(&option.name)) {
                    acts.push(set(Change::Option(option.name.clone(), value)));
                }
            }
        }
    }
    ui.add_space(6.0);
    kit_ui::group(ui, kit, ZOOM);
    let mut zoom = f32::from(placement.zoom);
    let range = app_state::layout::ZOOMS;
    let slider = ui.add(egui::Slider::new(&mut zoom, f32::from(*range.start())..=f32::from(*range.end())).integer());
    slider.widget_info(|| WidgetInfo::slider(true, f64::from(zoom), ZOOM));
    if slider.changed() && zoom.round() as u16 != placement.zoom {
        acts.push(set(Change::Zoom(zoom.round() as u16)));
    }
    ui.add_space(6.0);
    let add_below_id = Id::new(("add below menu", id.0));
    let add_below_btn = kit_ui::button(ui, kit, Kind::Secondary, Size::Small, ADD_BELOW);
    if add_below_btn.clicked() {
        kit_ui::popover_toggle(ui.ctx(), add_below_id, Some(add_below_btn.id));
    }
    if kit_ui::popover_is_open(ui.ctx(), add_below_id) {
        let sub_config = PopoverConfig::new(add_below_id, AnchorRect::of(add_below_btn.rect), ADD_BELOW)
            .align(PopoverAlign::Start)
            .width(240.0)
            .max_height(300.0)
            .padding(Vec2::splat(6.0))
            .opener(Some(add_below_btn.id));
        let sub = kit_ui::popover(ui.ctx(), kit, sub_config, |ui, sub_scope| {
            egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                for other in &app.pages().catalogue().views {
                    let row = kit_ui::menu_row(ui, kit, &MenuItem::new(&view_name(other)).icon(crate::catalogue::icon(&other.view)));
                    if row.clicked() {
                        acts.push(pages(PagesEvent::AddBelow { source: id, view: other.view.clone() }));
                        sub_scope.close();
                    }
                }
            });
        });
        if ui.ctx().input(|i| i.pointer.interact_pos().is_some_and(|p| sub.rect.contains(p))) {
            scope.keep_open();
        }
        if sub.closed {
            if sub.close_reason == Some(kit_ui::CloseReason::Escape) {
                scope.consume_escape();
            }
            kit_ui::popover_close(ui.ctx(), add_below_id, false);
        }
    }
}

pub fn option_control(ui: &mut Ui, kit: &Kit, option: &OptionEntry, value: Option<&OptionValue>) -> Option<OptionValue> {
    kit_ui::group(ui, kit, &option.label);
    match &option.kind {
        OptionKind::Choice { choices, default } => choice_option(ui, kit, choices, default, value),
        OptionKind::Toggle { default } => toggle_option(ui, &option.label, *default, value),
        OptionKind::Count { min, max, default } => count_option(ui, &option.label, *min, *max, *default, value),
        OptionKind::Country | OptionKind::Countries | OptionKind::Row { .. } | OptionKind::Rows { .. } => None,
    }
}

fn unset_summary(unset: app_state::layout::Unset, label: &str) -> String {
    match unset {
        app_state::layout::Unset::Follow => format!("{FOLLOW_HEADER}’s {}", label.to_lowercase()),
        app_state::layout::Unset::Choose => "None".to_owned(),
        app_state::layout::Unset::Every => "All".to_owned(),
    }
}

fn choice_option(ui: &mut Ui, kit: &Kit, choices: &[String], default: &str, value: Option<&OptionValue>) -> Option<OptionValue> {
    let current = match value {
        Some(OptionValue::Choice(choice)) => choice.as_str(),
        _ => default,
    };
    let mut out = None;
    kit_ui::tabs(ui, kit, |ui| {
        for choice in choices {
            if kit_ui::tab(ui, kit, choice == current, choice).clicked() && choice != current {
                out = Some(OptionValue::Choice(choice.clone()));
            }
        }
    });
    out
}

fn toggle_option(ui: &mut Ui, label: &str, default: bool, value: Option<&OptionValue>) -> Option<OptionValue> {
    let mut on = match value {
        Some(OptionValue::Toggle(on)) => *on,
        _ => default,
    };
    ui.checkbox(&mut on, label).changed().then_some(OptionValue::Toggle(on))
}

fn count_option(ui: &mut Ui, label: &str, min: u32, max: u32, default: Option<u32>, value: Option<&OptionValue>) -> Option<OptionValue> {
    let current = match value {
        Some(OptionValue::Count(count)) => *count,
        _ => default,
    };
    let mut shown = current.unwrap_or(min) as f64;
    let response = ui.add(egui::Slider::new(&mut shown, f64::from(min)..=f64::from(max)).integer());
    response.widget_info(|| WidgetInfo::slider(true, shown, label));
    let changed = response.changed();
    let next = Some(shown.round() as u32);
    (changed && next != current).then_some(OptionValue::Count(next))
}

fn country_options(entry: &ViewEntry) -> impl Iterator<Item = &OptionEntry> {
    entry.options.iter().filter(|option| matches!(option.kind, OptionKind::Country | OptionKind::Countries | OptionKind::Row { .. } | OptionKind::Rows { .. }))
}

struct Item<'a> {
    key: &'a str,
    label: std::borrow::Cow<'a, str>,
    art: Option<&'a std::sync::Arc<str>>,
}

enum Picked {
    Unset,
    Key(String),
}

struct Chooser<'a> {
    salt: (u32, &'a str),
    find: &'a str,
    items: Vec<Item<'a>>,
    rows: Result<(), String>,
    chosen: Vec<&'a str>,
    multi: bool,
    unset: &'a str,
    gone: &'a dyn Fn(&str) -> String,
    unknown: &'a dyn Fn(&str) -> String,
    nothing: &'a str,
}

fn country_row(ui: &mut Ui, kit: &Kit, item: &Item<'_>, flags: &BTreeMap<std::sync::Arc<str>, egui::TextureId>, selected: bool) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        if let Some(texture) = item.art.and_then(|art| flags.get(art)) {
            ui.add(egui::Image::new((*texture, Vec2::new(kit.c.tooltip_row_flag_width, kit.c.tooltip_row_flag_height))));
        }
        clicked = kit_ui::menu_row(ui, kit, &MenuItem::new(&item.label).checked(selected).reserve_icon_slot(false)).clicked();
    });
    clicked
}

fn choose(ui: &mut Ui, kit: &Kit, chooser: Chooser<'_>, flags: &BTreeMap<std::sync::Arc<str>, egui::TextureId>, scope: &mut PopoverScope) -> Option<Picked> {
    let c = &kit.c;
    let quiet = |ui: &mut Ui, text: String| {
        ui.label(kit.text(text, TypeRole::Body, c.overlay_quiet_ink));
    };
    let search_id = Id::new(("country search", chooser.salt.0, chooser.salt.1));
    let mut query = drafted(ui, search_id, String::new());
    let search = kit_ui::field(ui, kit, &mut query, chooser.find, search_id);
    scope.autofocus(&search);
    keep(ui, search_id, &query);
    let needle = query.trim().to_lowercase();
    let mut picked = None;
    if (!chooser.multi || !chooser.chosen.is_empty())
        && kit_ui::menu_row(ui, kit, &MenuItem::new(chooser.unset).checked(!chooser.multi && chooser.chosen.is_empty()).reserve_icon_slot(false)).clicked()
        && !chooser.chosen.is_empty()
    {
        picked = Some(Picked::Unset);
    }
    if let Err(why) = chooser.rows {
        quiet(ui, why);
        return picked;
    }
    if !chooser.items.is_empty() {
        for key in chooser.chosen.iter().filter(|key| !chooser.items.iter().any(|item| item.key == **key)) {
            quiet(ui, (chooser.gone)(*key));
        }
    }
    let filtered: Vec<&Item<'_>> = chooser.items.iter().filter(|item| needle.is_empty() || item.label.to_lowercase().contains(&needle) || item.key.to_lowercase().contains(&needle)).collect();
    if filtered.is_empty() {
        quiet(ui, if query.trim().is_empty() { chooser.nothing.to_owned() } else { (chooser.unknown)(query.trim()) });
        return picked;
    }
    egui::ScrollArea::vertical().id_salt(("countries", chooser.salt.0, chooser.salt.1)).max_height(c.picker_height).show_rows(ui, 34.0, filtered.len(), |ui, range| {
        for item in &filtered[range] {
            if country_row(ui, kit, item, flags, chooser.chosen.contains(&item.key)) {
                picked = Some(Picked::Key(item.key.to_owned()));
            }
        }
    });
    picked
}

fn named(row: &views::choices::Listed) -> std::borrow::Cow<'_, str> {
    match &row.group {
        Some(group) => std::borrow::Cow::Owned(format!("{} · {group}", row.label)),
        None => std::borrow::Cow::Borrowed(row.label.as_str()),
    }
}

fn value(picked: Picked, multi: bool, chosen: &[&str], one: fn(Option<String>) -> OptionValue, many: fn(Vec<String>) -> OptionValue) -> OptionValue {
    match (picked, multi) {
        (Picked::Unset, false) => one(None),
        (Picked::Unset, true) => many(Vec::new()),
        (Picked::Key(key), false) => one(Some(key)),
        (Picked::Key(key), true) => {
            let mut next: Vec<String> = chosen.iter().map(|chosen| (*chosen).to_owned()).collect();
            match next.iter().position(|chosen| *chosen == key) {
                Some(at) => {
                    next.remove(at);
                }
                None => next.push(key),
            }
            many(next)
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "countries popover reads choices for one placement and writes changes")]
fn countries(ui: &mut Ui, kit: &Kit, placement: &Placement, entry: &ViewEntry, chooser: &CountryChooser<'_>, scope: &mut PopoverScope, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    let c = &kit.c;
    let mut offered = false;
    let country_gone = |tag: &str| format!("{tag} isn’t in this recording at this date.");
    for option in country_options(entry) {
        offered = true;
        kit_ui::group(ui, kit, &option.label);
        let salt = (placement.id.0, option.name.as_str());
        let saved = placement.options.get(&option.name);
        let picked = match option.kind {
            OptionKind::Country | OptionKind::Countries => {
                let multi = option.kind == OptionKind::Countries;
                let chosen: Vec<&str> = match saved {
                    Some(OptionValue::Country(Some(tag))) => vec![tag.as_str()],
                    Some(OptionValue::Countries(tags)) => tags.iter().map(String::as_str).collect(),
                    _ => Vec::new(),
                };
                let unset = match (multi, option.name == app_state::layout::COUNTRY_OPTION) {
                    (true, _) => CLEAR_COUNTRIES,
                    (false, true) => FOLLOW_HEADER,
                    (false, false) => CLEAR_COUNTRY,
                };
                let items = chooser.list.iter().map(|country| Item { key: &country.tag, label: country.label().into(), art: country.art.as_ref() }).collect();
                let asked = Chooser { salt, find: crate::header::FIND_COUNTRY, items, rows: Ok(()), chosen: chosen.clone(), multi, unset, gone: &country_gone, unknown: &country_gone, nothing: "No countries at this date." };
                choose(ui, kit, asked, chooser.flags, scope).map(|picked| value(picked, multi, &chosen, OptionValue::Country, OptionValue::Countries))
            }
            OptionKind::Row { unset } | OptionKind::Rows { unset } => {
                let Some((spec, choices)) = crate::catalogue::choices(&placement.view, &option.name) else { continue };
                let multi = matches!(option.kind, OptionKind::Rows { .. });
                let chosen: Vec<&str> = match saved {
                    Some(OptionValue::Row(Some(key))) => vec![key.as_str()],
                    Some(OptionValue::Rows(keys)) => keys.iter().map(String::as_str).collect(),
                    _ => Vec::new(),
                };
                let follow = unset_summary(app_state::layout::Unset::Follow, &option.label);
                let unset = match (multi, unset) {
                    (true, _) => CLEAR_COUNTRIES,
                    (false, app_state::layout::Unset::Follow) => follow.as_str(),
                    (false, _) => CLEAR_COUNTRY,
                };
                let (items, rows) = match chooser.listed(placement.id, &option.name) {
                    Some(Ok(listed)) => (listed.iter().map(|row| Item { key: &row.key, label: named(row), art: row.art.as_ref().map(|art| &art.handle) }).collect(), Ok(())),
                    Some(Err(why)) => (Vec::new(), Err(why.clone())),
                    None => (Vec::new(), Err(NOT_READ_YET.to_owned())),
                };
                let gone = |key: &str| format!("{}.", views::choices::absent(spec, &[key]));
                let unknown = |query: &str| format!("{query} isn’t among the choices at this hour.");
                let asked = Chooser { salt, find: choices.find, items, rows, chosen: chosen.clone(), multi, unset, gone: &gone, unknown: &unknown, nothing: NOTHING_TO_CHOOSE };
                choose(ui, kit, asked, chooser.flags, scope).map(|picked| value(picked, multi, &chosen, OptionValue::Row, OptionValue::Rows))
            }
            _ => None,
        };
        if let Some(value) = picked {
            acts.push(set(Change::Option(option.name.clone(), value)));
            if matches!(option.kind, OptionKind::Country | OptionKind::Row { .. }) {
                scope.close();
            }
        }
    }
    if !offered {
        ui.label(kit.text(NO_COUNTRY_CHOICE, TypeRole::Body, c.overlay_quiet_ink));
    }
}

const TIME_MODES: [(TimeKind, &str, &str); 4] = [
    (TimeKind::Follow, "Live", "Follow the playback clock"),
    (TimeKind::Campaign, "Whole campaign", "Show the whole campaign as it stood at the end"),
    (TimeKind::Pin, "Pinned", "Hold one moment while playback moves on"),
    (TimeKind::Range, "Date range", "Show a fixed stretch of the campaign"),
];

fn time_mode_disabled_reason(kind: TimeKind, supported: bool, has_campaign: bool) -> Option<&'static str> {
    if !supported {
        return Some(match kind {
            TimeKind::Follow => "This view doesn’t follow playback.",
            TimeKind::Campaign => "This view doesn’t support Whole campaign.",
            TimeKind::Pin => "This view doesn’t support pinning a moment.",
            TimeKind::Range => "This view shows one moment, not a date range.",
        });
    }
    if !has_campaign && matches!(kind, TimeKind::Pin | TimeKind::Range) {
        return Some(match kind {
            TimeKind::Pin => "Load a campaign to pin a moment.",
            TimeKind::Range => "Load a campaign to choose a date range.",
            _ => unreachable!(),
        });
    }
    None
}

#[expect(clippy::too_many_arguments, reason = "time popover renders the four-mode segmented control, pin row, and date range pickers")]
fn time(ui: &mut Ui, kit: &Kit, app: &App, placement: &Placement, entry: &ViewEntry, scope: &mut PopoverScope, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    use crate::components::calendar::{CalendarBounds, DatePickerConfig, date_time_picker, validate_hour};

    let c = &kit.c;
    let bounds = app.campaigns().shown().map(|(_, branch)| CalendarBounds::from_branch(branch));
    let sample_hour = app.sample().map(|sample| sample.hour());
    let refused_key = Id::new(("time popover refused", placement.id.0));
    let mut refused = if scope.just_opened {
        None
    } else {
        ui.ctx().data(|data| data.get_temp::<String>(refused_key))
    };

    ui.spacing_mut().item_spacing.y = 8.0;

    let mut chosen_kind = None;
    let current_kind = placement.time.kind();
    let has_campaign = bounds.is_some();
    time_segmented(ui, kit, current_kind, &entry.times, has_campaign, scope, &mut chosen_kind);

    if let Some(kind) = chosen_kind {
        refused = None;
        match kind {
            TimeKind::Follow => {
                if placement.time != TimeMode::Follow {
                    acts.push(set(Change::Time(TimeMode::Follow)));
                } else {
                    scope.close();
                }
            }
            TimeKind::Campaign => {
                if placement.time != TimeMode::Campaign {
                    acts.push(set(Change::Time(TimeMode::Campaign)));
                } else {
                    scope.close();
                }
            }
            TimeKind::Pin => {
                if let (Some(b), Some(hour)) = (&bounds, sample_hour) {
                    match validate_hour(b, hour) {
                        Ok(valid) => acts.push(set(Change::Time(TimeMode::Pin(valid)))),
                        Err(err) => refused = Some(format!("Can’t pin now: {}", err.message())),
                    }
                }
            }
            TimeKind::Range => {
                if let Some(b) = &bounds {
                    let next = match placement.time {
                        TimeMode::Range { from, to } => TimeMode::Range { from, to },
                        _ => {
                            let from = b.first_recorded_hour().unwrap_or(b.first);
                            let to = b.last_recorded_hour().unwrap_or(b.last).max(from);
                            TimeMode::Range { from, to }
                        }
                    };
                    if placement.time != next {
                        acts.push(set(Change::Time(next)));
                    }
                }
            }
        }
    }

    let needs_pin = !has_campaign && entry.times.contains(&TimeKind::Pin);
    let needs_range = !has_campaign && entry.times.contains(&TimeKind::Range);
    let campaign_note = match (needs_pin, needs_range) {
        (true, true) => Some("Load a campaign to pin a moment or choose a date range."),
        (true, false) => Some("Load a campaign to pin a moment."),
        (false, true) => Some("Load a campaign to choose a date range."),
        (false, false) => None,
    };
    if let Some(note) = campaign_note {
        ui.add(egui::Label::new(kit.text(note, TypeRole::Label, c.overlay_quiet_ink)).wrap());
    }

    if let Some(err) = &refused {
        ui.add(egui::Label::new(kit.text(err, TypeRole::Label, c.negative_ink)).wrap());
    }

    match placement.time {
        TimeMode::Pin(hour) => {
            let pin_text = match &bounds {
                Some(b) if b.contains(hour) => {
                    if b.gap_at(hour).is_some() {
                        format!("Holding {} (not recorded)", widget_core::date::format_date_time(hour))
                    } else {
                        format!("Holding {}", widget_core::date::format_date_time(hour))
                    }
                }
                _ => dashboard_engine::PINNED_OUTSIDE.to_owned(),
            };
            ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), c.button_small_height.max(32.0)), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let pin_btn = ui
                    .add_enabled_ui(bounds.is_some() && sample_hour.is_some(), |ui| kit_ui::button(ui, kit, Kind::Secondary, Size::Small, "Pin to now"))
                    .inner;
                if bounds.is_none() {
                    kit_ui::on_hover_tooltip(pin_btn.clone(), kit, "Load this campaign to pin a new moment", false);
                }
                if pin_btn.clicked()
                    && let (Some(b), Some(now_hour)) = (&bounds, sample_hour)
                {
                    match validate_hour(b, now_hour) {
                        Ok(valid) => {
                            refused = None;
                            acts.push(set(Change::Time(TimeMode::Pin(valid))));
                        }
                        Err(err) => refused = Some(format!("Can’t pin now: {}", err.message())),
                    }
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(kit.text(pin_text, TypeRole::Label, c.overlay_ink)).wrap());
                });
            });
        }
        TimeMode::Range { from, to } => {
            if let Some(b) = &bounds {
                let gap = 8.0;
                let field_w = ((ui.available_width() - gap) * 0.5).floor().max(100.0);
                let mut next_range = None;
                let mut child_escape = false;
                let mut child_hit = false;
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    ui.allocate_ui_with_layout(Vec2::new(field_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        let out = date_time_picker(
                            ui,
                            kit,
                            DatePickerConfig {
                                id: Id::new(("time range from", placement.id.0)),
                                label: "From",
                                hide_label: false,
                                value: Some(from),
                                other_value: Some(to),
                                bounds: Some(b),
                                commit_label: "Done",
                                require_armed: false,
                                muted_icon: false,
                                width: field_w,
                                align: PopoverAlign::Start,
                            },
                            None,
                        );
                        child_escape |= out.consumed_escape;
                        child_hit |= out.pointer_inside_popup;
                        if let Some(hour) = out.changed {
                            next_range = Some((hour, hour.max(to)));
                        }
                    });
                    ui.allocate_ui_with_layout(Vec2::new(field_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        let out = date_time_picker(
                            ui,
                            kit,
                            DatePickerConfig {
                                id: Id::new(("time range to", placement.id.0)),
                                label: "To",
                                hide_label: false,
                                value: Some(to),
                                other_value: Some(from),
                                bounds: Some(b),
                                commit_label: "Done",
                                require_armed: false,
                                muted_icon: false,
                                width: field_w,
                                align: PopoverAlign::End,
                            },
                            None,
                        );
                        child_escape |= out.consumed_escape;
                        child_hit |= out.pointer_inside_popup;
                        if let Some(hour) = out.changed {
                            next_range = Some((hour.min(from), hour));
                        }
                    });
                });
                if child_hit {
                    scope.keep_open();
                }
                if child_escape {
                    scope.consume_escape();
                }
                if let Some((next_from, next_to)) = next_range
                    && (next_from != from || next_to != to)
                {
                    acts.push(set(Change::Time(TimeMode::Range { from: next_from, to: next_to })));
                }
                if from < b.first || to > b.last {
                    ui.add(egui::Label::new(kit.text("Part of this date range is outside this campaign.", TypeRole::Label, c.negative_ink)).wrap());
                }
                let spanned = b.gaps_in_range(from, to);
                if !spanned.is_empty() {
                    let list: Vec<String> = spanned.iter().map(|&(a, z)| widget_core::date::format_date_range(a, z)).collect();
                    let label = if list.len() == 1 {
                        format!("Includes unrecorded gap: {}", list[0])
                    } else {
                        format!("Includes {} unrecorded gaps: {}", list.len(), list.join(", "))
                    };
                    ui.add(egui::Label::new(kit.text(label, TypeRole::Label, c.overlay_quiet_ink)).wrap());
                }
            }
        }
        TimeMode::Follow | TimeMode::Campaign => {}
    }

    match refused {
        Some(err) => ui.ctx().data_mut(|data| data.insert_temp(refused_key, err)),
        None => ui.ctx().data_mut(|data| data.remove::<String>(refused_key)),
    }
}

fn time_segmented(ui: &mut Ui, kit: &Kit, current: TimeKind, supported: &[TimeKind], has_campaign: bool, scope: &mut PopoverScope, chosen: &mut Option<TimeKind>) {
    let c = &kit.c;
    let avail_w = ui.available_width().max(200.0);
    let pad = c.tab_track_pad;
    let gap = c.tab_gap;
    let inner_w = (avail_w - pad * 2.0 - gap * (TIME_MODES.len() as f32 - 1.0)).max(120.0);
    let label_widths: Vec<f32> = TIME_MODES
        .iter()
        .map(|(_, label, _)| ui.painter().layout_no_wrap((*label).to_owned(), kit.font(TypeRole::Label), kit.ink(c.tab_ink)).size().x)
        .collect();
    let total_text: f32 = label_widths.iter().sum();
    let extra_per = ((inner_w - total_text).max(0.0) / TIME_MODES.len() as f32).floor();
    let track_frame = egui::Frame::new()
        .fill(kit.ink(c.tab_track_band))
        .stroke(Stroke::new(c.control_stroke, kit.ink(c.divider_line)))
        .corner_radius(kit.radius(c.control_radius))
        .inner_margin(Kit::margin(pad, pad));

    let mut focus_target = None;
    track_frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for ((kind, label, tooltip), text_w) in TIME_MODES.into_iter().zip(label_widths) {
                let reason = time_mode_disabled_reason(kind, supported.contains(&kind), has_campaign);
                let enabled = reason.is_none();
                let selected = kind == current;
                let width = (text_w + extra_per).max(text_w + 8.0);
                let (rect, response) = ui.allocate_exact_size(Vec2::new(width, c.tab_height), if enabled { Sense::click() } else { Sense::hover() });
                response.widget_info(|| {
                    let mut info = WidgetInfo::labeled(WidgetType::Button, enabled, label);
                    info.selected = selected.then_some(true);
                    info
                });
                let radius = kit.radius(c.chip_radius);
                if selected {
                    ui.painter().rect_filled(rect, radius, kit.ink(c.tab_selected_band));
                    ui.painter().rect_stroke(rect, radius, Stroke::new(c.control_stroke, kit.ink(c.divider_line)), StrokeKind::Inside);
                } else if enabled && (response.hovered() || response.has_focus()) {
                    ui.painter().rect_filled(rect, radius, kit.ink(c.row_hover_band));
                }
                if enabled && response.has_focus() {
                    ui.painter().rect_stroke(rect, radius, Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Outside);
                }
                let alpha = if enabled { 1.0 } else { c.disabled_opacity };
                let ink = if selected || (enabled && response.hovered()) { kit.ink(c.tab_selected_ink) } else { kit.ink(c.tab_ink) }.gamma_multiply(alpha);
                let role = if selected { TypeRole::LabelStrong } else { TypeRole::Label };
                let galley = ui.painter().layout_no_wrap(label.to_owned(), kit.font(role), ink);
                ui.painter().galley(egui::Align2::CENTER_CENTER.anchor_size(rect.center(), galley.size()).min, galley, ink);
                let tip = reason.unwrap_or(tooltip);
                kit_ui::on_hover_tooltip(response.clone(), kit, tip, false);
                if enabled && (focus_target.is_none() || selected) {
                    focus_target = Some(response.clone());
                }
                if enabled && response.clicked() {
                    *chosen = Some(kind);
                }
            }
        });
    });
    if let Some(target) = focus_target {
        scope.autofocus(&target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrange::SpotControls;

    #[test]
    fn each_widget_popover_anchors_to_its_own_header_control_rect() {
        let menu = egui::Rect::from_min_size(egui::pos2(460.0, 105.0), Vec2::splat(28.0));
        let time = egui::Rect::from_min_size(egui::pos2(380.0, 107.0), Vec2::new(72.0, 24.0));
        let view = egui::Rect::from_min_size(egui::pos2(300.0, 107.0), Vec2::new(72.0, 24.0));
        let country = egui::Rect::from_min_size(egui::pos2(200.0, 107.0), Vec2::new(92.0, 24.0));
        let spot = Spot {
            placement: PlacementId(1),
            title: "Factories".to_owned(),
            rect: egui::Rect::from_min_size(egui::pos2(100.0, 100.0), Vec2::new(400.0, 300.0)),
            controls: SpotControls {
                menu: Some(menu),
                country: Some(country),
                time: Some(time),
                view_menu: Some(view),
                icon: None,
                country_label: None,
                time_label: None,
                view_label: None,
            },
        };
        assert_eq!(control_anchor(&spot, Popover::Settings, 38.0).rect, menu);
        assert_eq!(control_anchor(&spot, Popover::Time, 38.0).rect, time);
        assert_eq!(control_anchor(&spot, Popover::View, 38.0).rect, view);
        assert_eq!(control_anchor(&spot, Popover::Countries, 38.0).rect, country);
    }
}

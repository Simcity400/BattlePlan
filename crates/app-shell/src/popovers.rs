use std::collections::BTreeMap;

use app_state::app::{App, AppEvent};
use app_state::frame::{Frames, FramesEvent, Popover};
use app_state::layout::{Change, Countries, Group, OptionEntry, OptionKind, OptionValue, PageId, PickerTarget, Placement, PlacementId, PresetEntry, Reads, TimeKind, TimeMode, ViewEntry, ViewRef};
use app_state::session::{Campaign, Slot};
use app_state::pages::{PageTask, PagesEvent, Panel, Shift};
use app_state::playback::{PlaybackEvent, Speed};
use egui::{Color32, CornerRadius, Id, Order, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType};
use scene_style::TypeRole;

use crate::arrange::{
    ADD, ADD_BELOW, CANCEL, CHOICES, CLEAR_COUNTRIES, CLEAR_COUNTRY, CLOSE, CLOSE_PICKER, CONFIRM_DELETE, CONFIRM_DISCARD, CONFIRM_RESET, CountryChooser,
    DELETE_PAGE, FIND_VIEW, FOLLOW_HEADER, NAME, NOT_AVAILABLE, NOT_READ_YET, NOTHING_TO_CHOOSE, REMOVE, RENAME, RESET_PAGES, RESET_WIDGET, SAVE, Spot,
    TITLE, UNDO, ZOOM, editing, own_views, view_name,
};
use crate::components::{
    self as kit_ui, AnchorRect, Confirmation, Kind, Kit, MenuItem, PopoverAlign, PopoverConfig, PopoverHeadingActions, Size, SurfaceLevel,
};
use crate::chrome::Act;
use crate::icons::{self, Icon};
use crate::menu::{Menu, build};

pub const NO_COUNTRY_CHOICE: &str = "This view has no country choice.";
pub const CAMPAIGN: &str = "Campaign";
pub const DEFAULT_CAMPAIGN: &str = "Default Campaign";
pub const CURRENT_CAMPAIGN: &str = "Current Campaign";
pub const OPEN_CAMPAIGNS: &str = "Open";
pub const OPEN_ANOTHER: &str = "Open Another Recording";
pub const FIND_RECORDING: &str = "Find a recording";
pub const NO_MATCHING_RECORDINGS: &str = "No matching recordings.";
pub const ALL_OPEN: &str = "Every recording in your folder is already open.";
pub const READING_FOLDER: &str = "Reading your recordings folder…";
pub const CHOOSE_CAMPAIGN: &str = "Choose the Widget’s Campaign";
pub const NOT_LOADED: &str = "(not loaded)";

pub fn campaign_label(app: &App, reads: Reads) -> String {
    match reads {
        Reads::Shown => DEFAULT_CAMPAIGN.to_owned(),
        Reads::Role(role) => match app.campaigns().slot(role).map(Slot::state) {
            Some(Campaign::Open { recording, .. }) => app.notes().value().name(recording).to_owned(),
            _ => format!("Campaign {} {NOT_LOADED}", role.0),
        },
    }
}

pub fn campaign_control(label: &str) -> String {
    format!("Widget campaign: {label}")
}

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
        Popover::Settings => "Widget Settings",
        Popover::Countries => "Countries",
        Popover::Time => "Time",
        Popover::View => "View",
        Popover::Measure => views::MEASURE,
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

#[derive(Clone, Copy)]
enum CatalogueCard<'a> {
    View(&'a ViewEntry),
    Preset(&'a PresetEntry),
}

impl<'a> CatalogueCard<'a> {
    fn matches_target(self, target: &PickerTarget) -> bool {
        match (self, target) {
            (CatalogueCard::View(entry), PickerTarget::View(view)) => entry.view == *view,
            (CatalogueCard::Preset(preset), PickerTarget::Preset(id)) => preset.id == *id,
            _ => false,
        }
    }

    fn same(self, other: CatalogueCard<'_>) -> bool {
        match (self, other) {
            (CatalogueCard::View(a), CatalogueCard::View(b)) => a.view == b.view,
            (CatalogueCard::Preset(a), CatalogueCard::Preset(b)) => a.id == b.id,
            _ => false,
        }
    }

    fn view_ref(self) -> &'a ViewRef {
        match self {
            CatalogueCard::View(entry) => &entry.view,
            CatalogueCard::Preset(preset) => &preset.view,
        }
    }

    fn label(self) -> String {
        match self {
            CatalogueCard::View(entry) => view_name(entry),
            CatalogueCard::Preset(preset) => preset.title.clone(),
        }
    }

    fn heading(self) -> &'a str {
        match self {
            CatalogueCard::View(entry) => &entry.title,
            CatalogueCard::Preset(preset) => &preset.title,
        }
    }

    fn category(self) -> &'a str {
        match self {
            CatalogueCard::View(entry) => &entry.category,
            CatalogueCard::Preset(preset) => &preset.category,
        }
    }

    fn matches_query(self, query: &str) -> bool {
        match self {
            CatalogueCard::View(entry) => matches(entry, query),
            CatalogueCard::Preset(preset) => {
                let query = query.trim().to_lowercase();
                query.is_empty() || preset.title.to_lowercase().contains(&query) || preset.category.to_lowercase().contains(&query)
            }
        }
    }

    fn placed_count(self, catalogue: &app_state::layout::Catalogue, placed: &[Placement]) -> usize {
        match self {
            CatalogueCard::View(entry) => placed.iter().filter(|placement| catalogue.matches_view_entry(placement, &entry.view)).count(),
            CatalogueCard::Preset(preset) => placed.iter().filter(|placement| preset.matches(placement)).count(),
        }
    }

    fn pick_event(self) -> PagesEvent {
        match self {
            CatalogueCard::View(entry) => PagesEvent::Pick(entry.view.clone()),
            CatalogueCard::Preset(preset) => PagesEvent::PickPreset(preset.id.clone()),
        }
    }

    fn add_event(self) -> PagesEvent {
        match self {
            CatalogueCard::View(entry) => PagesEvent::Add(entry.view.clone()),
            CatalogueCard::Preset(preset) => PagesEvent::AddPreset(preset.id.clone()),
        }
    }
}

fn picker_cards<'a>(catalogue: &'a app_state::layout::Catalogue, query: &str) -> Vec<(&'a str, Vec<CatalogueCard<'a>>)> {
    let mut groups: Vec<(&str, Vec<CatalogueCard<'a>>)> = Vec::new();
    let mut emitted = vec![false; catalogue.presets.len()];
    let mut push = |category: &'a str, card: CatalogueCard<'a>| {
        if !card.matches_query(query) {
            return;
        }
        match groups.iter_mut().find(|(group, _)| *group == category) {
            Some((_, entries)) => entries.push(card),
            None => groups.push((category, vec![card])),
        }
    };
    for entry in &catalogue.views {
        push(entry.category.as_str(), CatalogueCard::View(entry));
        for (idx, preset) in catalogue.presets.iter().enumerate() {
            if !emitted[idx] && preset.view == entry.view && preset.category == entry.category {
                emitted[idx] = true;
                push(preset.category.as_str(), CatalogueCard::Preset(preset));
            }
        }
    }
    for (idx, preset) in catalogue.presets.iter().enumerate() {
        if !emitted[idx] {
            push(preset.category.as_str(), CatalogueCard::Preset(preset));
        }
    }
    groups
}

pub fn drafted(ctx: &egui::Context, id: Id, saved: String) -> String {
    if ctx.memory(|memory| memory.has_focus(id)) {
        ctx.data(|data| data.get_temp::<String>(id)).unwrap_or(saved)
    } else {
        saved
    }
}

pub fn keep(ctx: &egui::Context, id: Id, text: &str) {
    ctx.data_mut(|data| data.insert_temp(id, text.to_owned()));
}

#[derive(Clone, Copy)]
enum PageAction {
    Rename,
    MoveUp,
    MoveDown,
    Delete,
    Reset,
}

pub fn page_actions(ctx: &egui::Context, kit: &Kit, app: &App, page: &PageId, id: Id, anchor: AnchorRect, acts: &mut Vec<Act>) {
    let document = app.pages().document();
    let Some(index) = document.pages.iter().position(|each| each.id == *page) else {
        kit_ui::popover_close(ctx, id, false);
        return;
    };
    let label = document.pages[index].label.clone();
    let delete_title = format!("Delete “{label}”?");
    let only_page = document.pages.len() <= 1;
    let entries = [
        (PageAction::Rename, MenuItem::new(RENAME).icon(Icon::Edit).hint("F2")),
        (PageAction::MoveUp, MenuItem::new("Move Page Up").icon(Icon::ChevronUp).disabled(index == 0)),
        (PageAction::MoveDown, MenuItem::new("Move Page Down").icon(Icon::ChevronDown).disabled(index + 1 >= document.pages.len())),
        (
            PageAction::Delete,
            MenuItem::new(DELETE_PAGE)
                .icon(Icon::Trash)
                .danger(true)
                .disabled(only_page)
                .hint(if only_page { "Keep at least one page" } else { "" })
                .confirm(Confirmation { title: &delete_title, detail: "Its widgets and layouts are removed.", action: CONFIRM_DELETE }),
        ),
        (
            PageAction::Reset,
            MenuItem::new(RESET_PAGES)
                .icon(Icon::Refresh)
                .danger(true)
                .confirm(Confirmation { title: "Reset all pages?", detail: "Every page returns to its default widgets.", action: "Reset All Pages" }),
        ),
    ];
    let actions: Vec<PageAction> = entries.iter().map(|(action, _)| *action).collect();
    let items: Vec<MenuItem<'_>> = entries
        .into_iter()
        .map(|(_, mut item)| {
            if item.hint == Some("") {
                item.hint = None;
            }
            item
        })
        .collect();
    let out = kit_ui::context_menu(ctx, kit, id, anchor, crate::chrome::PAGE_ACTIONS, &items);
    if let Some(action) = out.chosen.and_then(|at| actions.get(at).copied()) {
        let page = page.clone();
        match action {
            PageAction::Rename => acts.push(pages(PagesEvent::BeginRename(page))),
            PageAction::MoveUp => acts.push(pages(PagesEvent::MovePage(page, Shift::Up))),
            PageAction::MoveDown => acts.push(pages(PagesEvent::MovePage(page, Shift::Down))),
            PageAction::Delete => {
                acts.push(pages(PagesEvent::DeletePage(page)));
                acts.push(pages(PagesEvent::Confirm));
            }
            PageAction::Reset => acts.push(pages(PagesEvent::ResetPages)),
        }
    }
    if out.closed {
        kit_ui::popover_close(ctx, id, false);
    }
}

fn speed_tooltip(speed: Speed) -> String {
    let hours = speed.hours_per_second();
    if hours == 1.0 {
        "1 game hour per second".to_owned()
    } else {
        format!("{hours} game hours per second")
    }
}

pub const PLAYBACK_SPEED: &str = "Playback Speed";

pub(crate) fn speed_popover(ctx: &egui::Context, kit: &Kit, current: Speed, id: Id, anchor: AnchorRect, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let config = PopoverConfig::new(id, anchor, PLAYBACK_SPEED).align(PopoverAlign::End).min_width(c.widget_menu_min_width).padding(Vec2::splat(c.widget_menu_pad)).opener(kit_ui::popover_opener(ctx, id));
    let speeds: Vec<(Speed, String)> = Speed::all().map(|speed| (speed, speed.label())).collect();
    let out = crate::menu::popover(ctx, kit, config, |m| {
        let c = m.kit.c;
        m.boxed(taffy::Style { padding: crate::menu::build::pad(c.menu_row_pad_x, c.menu_row_pad_y), ..crate::menu::build::row(0.0) }, |m| m.group(PLAYBACK_SPEED));
        let mut rows = Vec::new();
        let mut chosen = None;
        for (speed, label) in &speeds {
            let selected = *speed == current;
            let response = m.item_as(id.with(("speed", label.as_str())), &MenuItem::new(label).checked(selected).reserve_icon_slot(false));
            let response = kit_ui::on_hover_tooltip(response, &m.kit, &speed_tooltip(*speed), true);
            rows.push(response.id);
            if selected {
                chosen = Some(response.clone());
            }
            if response.clicked() {
                if *speed != current {
                    acts.push(Act::app(AppEvent::Playback(PlaybackEvent::Speed(*speed))));
                }
                m.scope.close();
            }
        }
        m.separator();
        let custom_id = id.with("custom");
        let (mut shown, mut text) = if m.scope.just_opened { (false, custom_text(current)) } else { m.ctx().data(|data| data.get_temp::<(bool, String)>(custom_id)).unwrap_or_else(|| (false, custom_text(current))) };
        let pressed = m.item_as(custom_id.with("row"), &MenuItem::new(CUSTOM_SPEED).checked(!current.is_preset()).reserve_icon_slot(false));
        rows.push(pressed.id);
        let focus_field = pressed.clicked();
        shown |= focus_field;
        if (shown || !current.is_preset())
            && let Some(speed) = custom_speed_row(m, custom_id.with("field"), &mut text, focus_field)
        {
            if speed != current {
                acts.push(Act::app(AppEvent::Playback(PlaybackEvent::Speed(speed))));
            }
            m.scope.close();
        }
        m.ctx().data_mut(|data| data.insert_temp(custom_id, (shown, text)));
        m.scope.autofocus(&chosen.unwrap_or(pressed));
        kit_ui::menu_keys(&m.ctx(), &rows);
    });
    if out.closed {
        kit_ui::popover_close(ctx, id, false);
    }
}

fn custom_speed_row(m: &mut crate::menu::Menu<'_>, id: Id, text: &mut String, focus: bool) -> Option<Speed> {
    let c = m.kit.c;
    let valid = custom_speed(text).is_some();
    let mut applied = None;
    m.boxed(taffy::Style { padding: crate::menu::build::pad(c.menu_row_pad_x, c.menu_row_pad_y), ..crate::menu::build::column(c.menu_item_gap) }, |m| {
        m.row(c.popover_gap, |m| {
            let field = m.field(id, text, CUSTOM_SPEED_FIELD, "", None);
            if focus {
                field.request_focus();
            }
            m.text(SPEED_UNIT, c.speed_unit_font, c.quiet_ink);
            let apply = m.button_as(id.with("apply"), Kind::Primary, Size::Small, None, APPLY, valid);
            let entered = field.lost_focus() && m.ctx().input(|input| input.key_pressed(egui::Key::Enter));
            if apply.clicked() || entered {
                applied = custom_speed(text);
            }
        });
        m.note(&app_state::playback::custom_range());
    });
    applied
}

pub const SPEED_UNIT: &str = "h/s";
pub const CUSTOM_SPEED: &str = "Custom…";
pub const CUSTOM_SPEED_FIELD: &str = "Custom speed in game hours per second";
pub const APPLY: &str = "Apply";

fn custom_text(current: Speed) -> String {
    current.hours_per_second().to_string()
}

fn custom_speed(text: &str) -> Option<Speed> {
    text.trim().parse::<f64>().ok().and_then(|hours| Speed::custom(hours).ok())
}

pub fn panel_overlays(ctx: &egui::Context, kit: &Kit, app: &App, panel: &Panel, unavailable: &BTreeMap<ViewRef, String>, acts: &mut Vec<Act>) {
    match panel {
        Panel::Closed => {}
        Panel::Picker { query, chosen } => catalogue_modal(ctx, kit, app, query, chosen.as_ref(), unavailable, acts),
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
        header_tooltips(ctx, kit, app, spots, chooser, pointer);
    }
}

fn undo_toast(ctx: &egui::Context, kit: &Kit, spots: &[Spot], grid: egui::Rect, placement: PlacementId, left: f64, acts: &mut Vec<Act>) {
    let title = spots.iter().find(|spot| spot.placement == placement).map(|spot| spot.title.clone()).unwrap_or_default();
    let at = egui::pos2(grid.center().x, grid.bottom() - kit.c.button_height - kit.space(scene_style::SpaceRole::Xl));
    egui::Area::new(Id::new("undo toast")).order(Order::Foreground).pivot(egui::Align2::CENTER_TOP).fixed_pos(at).show(ctx, |ui| {
        kit_ui::floating(ui, kit, kit_ui::overlay_plate(kit, SurfaceLevel::Overlay), |ui, kit| {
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
    kit_ui::modal(ctx, kit, "rename page", |ui, kit| {
        kit_ui::heading(ui, kit, "Rename Page");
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
    kit_ui::modal(ctx, kit, title, |ui, kit| {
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

fn catalogue_modal(ctx: &egui::Context, kit: &Kit, app: &App, query: &str, chosen: Option<&PickerTarget>, unavailable: &BTreeMap<ViewRef, String>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let viewport = ctx.content_rect();
    let inset = c.catalogue_inset + c.catalogue_inset;
    let width = c.catalogue_max_width.min((viewport.width() - inset).max(c.catalogue_min_width));
    let height = c.catalogue_max_height.min((viewport.height() - inset).max(c.catalogue_min_height));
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

    let placed: &[Placement] = match editing(app) {
        Some((draft, _)) => draft,
        None => &app.pages().document().shown().layout().placements,
    };
    let catalogue = app.pages().catalogue();
    let all_groups = picker_cards(catalogue, "");
    let filtered_groups = picker_cards(catalogue, query);
    let total_matching: usize = filtered_groups.iter().map(|(_, entries)| entries.len()).sum();
    let on_page_matching: usize = filtered_groups.iter().flat_map(|(_, entries)| entries.iter()).filter(|entry| entry.placed_count(catalogue, placed) > 0).count();
    let visible: Vec<CatalogueCard<'_>> = filtered_groups
        .iter()
        .flat_map(|(group, entries)| match &filter {
            CatalogueFilter::All => entries.clone(),
            CatalogueFilter::OnPage => entries.iter().copied().filter(|entry| entry.placed_count(catalogue, placed) > 0).collect(),
            CatalogueFilter::Category(cat) if cat == group => entries.clone(),
            CatalogueFilter::Category(_) => Vec::new(),
        })
        .collect();
    let selected_entry = chosen
        .and_then(|target| visible.iter().copied().find(|entry| entry.matches_target(target)))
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

    kit_ui::modal_window(ctx, kit, "picker", "Add Widgets", Vec2::new(width, height), |ui, kit| {
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::Frame::new().inner_margin(Kit::insets(c.catalogue_header_pad_left, c.catalogue_pad, c.catalogue_pad, 0.0)).show(ui, |ui| {
            let head = kit_ui::popover_heading(ui, kit, "Add Widgets", PopoverHeadingActions { reset: None, delete: None, close: CLOSE_PICKER });
            if head.close {
                close_now = true;
            }
        });
        egui::Frame::new().inner_margin(Kit::insets(c.catalogue_section_pad_x, c.catalogue_section_pad_x, c.catalogue_card_gap, c.catalogue_pad)).show(ui, |ui| {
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

        let show_details = viewport.width() > c.catalogue_details_below;
        let details_w = if show_details { (width * c.catalogue_details_ratio).clamp(c.catalogue_details_min_width, c.catalogue_details_max_width) } else { 0.0 };
        let body_h = ui.available_height().max(c.popover_min_size);
        let cards_w = (ui.available_width() - c.catalogue_rail_width - details_w).max(c.popover_min_size);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(Vec2::new(c.catalogue_rail_width, body_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                let rail_rect = ui.max_rect();
                egui::ScrollArea::vertical().id_salt("catalogue rail").max_height(body_h).show(ui, |ui| {
                    egui::Frame::new().inner_margin(Kit::insets(c.menu_row_pad_x, c.menu_row_pad_x, 0.0, c.catalogue_pad)).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        if catalogue_rail_row(ui, kit, Icon::Grid, "All Widgets", total_matching, filter == CatalogueFilter::All, true).clicked() {
                            filter = CatalogueFilter::All;
                        }
                        if catalogue_rail_row(ui, kit, Icon::Check, "On This Page", on_page_matching, filter == CatalogueFilter::OnPage, true).clicked() {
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
                ui.painter().line_segment([egui::pos2(rail_rect.right(), rail_rect.top()), egui::pos2(rail_rect.right(), rail_rect.bottom())], Stroke::new(c.control_stroke, kit.ink(c.divider_line)));
            });

            ui.allocate_ui_with_layout(Vec2::new(cards_w, body_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                egui::ScrollArea::vertical().id_salt("catalogue cards").max_height(body_h).show(ui, |ui| {
                    egui::Frame::new().inner_margin(Kit::insets(c.popover_pad, c.popover_pad, 0.0, c.popover_pad)).show(ui, |ui| {
                        if visible.is_empty() {
                            ui.add_space(c.catalogue_control_height);
                            ui.vertical_centered(|ui| {
                                let empty = if !query.trim().is_empty() {
                                    format!("No widgets match “{}”.", query.trim())
                                } else if filter == CatalogueFilter::OnPage {
                                    "No widgets on this page yet.".to_owned()
                                } else {
                                    "No widgets in this category.".to_owned()
                                };
                                ui.label(kit.text(empty, TypeRole::Body, c.overlay_quiet_ink));
                            });
                            return;
                        }
                        let avail = ui.available_width().max(c.catalogue_card_min_width);
                        let cols = ((avail + c.catalogue_card_gap) / (c.catalogue_card_min_width + c.catalogue_card_gap)).floor().max(1.0) as usize;
                        let card_w = ((avail - c.catalogue_card_gap * (cols as f32 - 1.0)) / cols as f32).floor().max(c.catalogue_card_min_width);
                        ui.spacing_mut().item_spacing.y = c.catalogue_card_gap;
                        for row_entries in visible.chunks(cols) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = c.catalogue_card_gap;
                                for &entry in row_entries {
                                    let why = unavailable.get(entry.view_ref()).map(String::as_str);
                                    let is_selected = selected_entry.is_some_and(|sel| sel.same(entry));
                                    let count = entry.placed_count(catalogue, placed);
                                    let (picked, added) = catalogue_card(ui, kit, entry, count, is_selected, why, Vec2::new(card_w, c.catalogue_card_height));
                                    if picked {
                                        acts.push(pages(entry.pick_event()));
                                    }
                                    if added && why.is_none() {
                                        acts.push(pages(entry.add_event()));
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
                    ui.painter().line_segment([egui::pos2(det_rect.left(), det_rect.top()), egui::pos2(det_rect.left(), det_rect.bottom())], Stroke::new(c.control_stroke, kit.ink(c.divider_line)));
                    egui::Frame::new().inner_margin(Kit::insets(c.catalogue_section_pad_x, c.catalogue_section_pad_x, 0.0, c.catalogue_section_pad_x)).show(ui, |ui| {
                        catalogue_details(ui, kit, catalogue, selected_entry, unavailable, acts);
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
    let height = c.catalogue_control_height;
    let focused = ui.memory(|memory| memory.has_focus(id));
    let frame = egui::Frame::new()
        .fill(kit.ink(c.row_hover_band))
        .corner_radius(kit.radius(c.control_radius))
        .stroke(if focused { Stroke::new(c.control_stroke, kit.ink(c.guide_line)) } else { Stroke::NONE })
        .inner_margin(Kit::insets(c.catalogue_pad, c.catalogue_search_gap, 0.0, 0.0));
    frame
        .show(ui, |ui| {
            ui.set_min_size(Vec2::new((width - c.catalogue_pad - c.catalogue_search_gap).max(c.catalogue_search_min_width), height));
            ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), height), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = c.catalogue_search_gap;
                let (kbd_rect, _) = ui.allocate_exact_size(Vec2::splat(c.catalogue_kbd_size), Sense::hover());
                ui.painter().rect_stroke(kbd_rect, kit.radius(scene_style::RadiusRole::Mark), Stroke::new(c.control_stroke, kit.ink(c.divider_line)), StrokeKind::Inside);
                let slash = ui.painter().layout_no_wrap("/".to_owned(), kit.font(TypeRole::Micro), kit.ink(c.overlay_quiet_ink));
                ui.painter().galley(egui::Align2::CENTER_CENTER.anchor_size(kbd_rect.center(), slash.size()).min, slash, kit.ink(c.overlay_quiet_ink));
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = c.catalogue_search_gap;
                    icons::draw(ui, c.menu_icon_size, Icon::Search, kit.ink(c.overlay_quiet_ink));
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
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, c.catalogue_rail_row_height), if enabled { Sense::click() } else { Sense::hover() });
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
    let icon_rect = egui::Rect::from_center_size(egui::pos2(rect.left() + c.catalogue_rail_pad_left + f32::midpoint(c.menu_icon_size, 0.0), rect.center().y), Vec2::splat(c.menu_icon_size));
    icons::paint(ui.painter(), icon_rect, icon, icon_ink);
    let count_str = count.to_string();
    let count_ink = kit.ink(c.overlay_quiet_ink).gamma_multiply(alpha);
    let count_galley = ui.painter().layout_no_wrap(count_str, kit.font(TypeRole::Label), count_ink);
    let count_x = rect.right() - c.catalogue_rail_pad_right - count_galley.size().x;
    ui.painter().galley(egui::pos2(count_x, rect.center().y - f32::midpoint(count_galley.size().y, 0.0)), count_galley, count_ink);
    let label_max = (count_x - (icon_rect.right() + c.catalogue_rail_gap) - c.popover_gap).max(c.catalogue_rail_label_min_width);
    let label_galley = ui.painter().layout(label.to_owned(), kit.font(TypeRole::Ui), text_ink, label_max);
    ui.painter().galley(egui::pos2(icon_rect.right() + c.catalogue_rail_gap, rect.center().y - f32::midpoint(label_galley.size().y, 0.0)), label_galley, text_ink);
    response
}

fn catalogue_card(ui: &mut Ui, kit: &Kit, entry: CatalogueCard<'_>, placed: usize, selected: bool, unavailable: Option<&str>, size: Vec2) -> (bool, bool) {
    let c = &kit.c;
    let enabled = unavailable.is_none();
    let (rect, response) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let label = entry.label();
    let accessible = match unavailable {
        Some(_) => format!("{label} · {NOT_AVAILABLE}"),
        None => label.clone(),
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
    let tile_rect = egui::Rect::from_center_size(egui::pos2(rect.center().x, rect.top() + c.catalogue_pad + f32::midpoint(c.catalogue_card_tile_size, 0.0)), Vec2::splat(c.catalogue_card_tile_size));
    ui.painter().rect_filled(tile_rect, kit.radius(c.chip_radius), kit.ink(c.row_selected_band).gamma_multiply(alpha));
    let icon_rect = egui::Rect::from_center_size(tile_rect.center(), Vec2::splat(c.catalogue_card_icon_size));
    let icon = crate::catalogue::icon(entry.view_ref());
    icons::paint(ui.painter(), icon_rect, icon, kit.ink(c.primary_band).gamma_multiply(alpha));

    let title_ink = kit.ink(c.overlay_ink).gamma_multiply(alpha);
    let mut job = egui::text::LayoutJob::single_section(label, crate::style::text_format(&kit.tokens, TypeRole::LabelStrong, title_ink));
    job.wrap.max_width = (rect.width() - c.catalogue_card_pad_x - c.catalogue_card_pad_x).max(c.catalogue_card_text_min_width);
    job.wrap.max_rows = c.catalogue_card_title_lines_count as usize;
    job.wrap.overflow_character = Some('…');
    job.halign = egui::Align::Center;
    let title_galley = ui.painter().layout_job(job);
    let title_h = title_galley.size().y;
    let title_y = tile_rect.bottom() + c.popover_gap;
    ui.painter().galley(egui::pos2(rect.center().x, title_y), title_galley, title_ink);

    let sub_y = title_y + title_h + c.menu_item_gap;
    if let Some(why) = unavailable {
        let note_ink = kit.ink(c.overlay_quiet_ink);
        let note = ui.painter().layout_no_wrap(NOT_AVAILABLE.to_owned(), kit.font(TypeRole::Micro), note_ink);
        ui.painter().galley(egui::pos2(rect.center().x - f32::midpoint(note.size().x, 0.0), sub_y), note, note_ink);
        kit_ui::on_hover_tooltip(response.clone(), kit, why, false);
    } else if placed > 0 {
        let placed_text = if placed > 1 { format!("On page ×{placed}") } else { "On Page".to_owned() };
        let note_ink = kit.ink(c.positive_ink);
        let note = ui.painter().layout_no_wrap(placed_text, kit.font(TypeRole::Micro), note_ink);
        ui.painter().galley(egui::pos2(rect.center().x - f32::midpoint(note.size().x, 0.0), sub_y), note, note_ink);
    }

    let mut quick_added = false;
    if enabled && (hovered || selected) {
        let add_rect = egui::Rect::from_min_size(egui::pos2(rect.right() - c.catalogue_quick_add_size - c.menu_item_gap, rect.top() + c.menu_item_gap), Vec2::splat(c.catalogue_quick_add_size));
        let add_resp = ui.interact(add_rect, response.id.with("quick add"), Sense::click());
        add_resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("Add {}", entry.heading())));
        if add_resp.hovered() {
            ui.painter().rect_filled(add_rect, kit.radius(c.chip_radius), kit.ink(c.button_press_band));
        }
        let plus_ink = if add_resp.hovered() { kit.ink(c.overlay_ink) } else { kit.ink(c.overlay_quiet_ink) };
        icons::paint(ui.painter(), egui::Rect::from_center_size(add_rect.center(), Vec2::splat(c.popover_small_icon_size)), Icon::Plus, plus_ink);
        if add_resp.clicked() {
            quick_added = true;
        }
    }

    let picked = enabled && response.clicked();
    let added = enabled && (quick_added || response.double_clicked() || (response.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter))));
    (picked, added)
}

fn catalogue_details(ui: &mut Ui, kit: &Kit, catalogue: &app_state::layout::Catalogue, entry: Option<CatalogueCard<'_>>, unavailable: &BTreeMap<ViewRef, String>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let Some(entry) = entry else {
        ui.centered_and_justified(|ui| {
            ui.label(kit.text("Choose a widget to see it here.", TypeRole::Body, c.overlay_quiet_ink));
        });
        return;
    };
    let why = unavailable.get(entry.view_ref());
    let icon = crate::catalogue::icon(entry.view_ref());
    let avail_w = ui.available_width();
    let preview_h = c.catalogue_preview_max_height.min((ui.available_height() - c.catalogue_preview_max_height).max(c.catalogue_preview_min_height));
    let (preview_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, preview_h), Sense::hover());
    ui.painter().rect_filled(preview_rect, kit.radius(c.control_radius), kit.ink(c.row_hover_band));
    ui.painter().rect_stroke(preview_rect, kit.radius(c.control_radius), Stroke::new(c.control_stroke, kit.ink(c.divider_line)), StrokeKind::Inside);
    let big_icon = egui::Rect::from_center_size(egui::pos2(preview_rect.center().x, preview_rect.center().y - c.catalogue_pad), Vec2::splat(c.catalogue_preview_icon_size));
    icons::paint(ui.painter(), big_icon, icon, kit.ink(c.overlay_quiet_ink));
    let preview_note = ui.painter().layout_no_wrap(entry.label(), kit.font(TypeRole::Label), kit.ink(c.overlay_quiet_ink));
    ui.painter().galley(egui::pos2(preview_rect.center().x - f32::midpoint(preview_note.size().x, 0.0), big_icon.bottom() + c.catalogue_search_gap), preview_note, kit.ink(c.overlay_quiet_ink));

    ui.add_space(c.catalogue_details_title_gap);
    kit_ui::heading(ui, kit, entry.heading());
    ui.add_space(c.popover_gap);
    let view_entry = catalogue.view(entry.view_ref());
    let scope_tag = if view_entry.is_some_and(|view| view.times.contains(&TimeKind::Range)) { "Over time" } else { "One moment" };
    let country_tag = view_entry.and_then(|view| {
        if view.options.iter().any(|opt| opt.kind == OptionKind::Countries) {
            Some("Several countries")
        } else if view.options.iter().any(|opt| opt.kind == OptionKind::Country) {
            Some("One country")
        } else {
            None
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(c.popover_gap);
        detail_tag(ui, kit, entry.category(), true);
        detail_tag(ui, kit, scope_tag, false);
        if let Some(tag) = country_tag {
            detail_tag(ui, kit, tag, false);
        }
        if matches!(entry, CatalogueCard::Preset(_)) {
            detail_tag(ui, kit, "Preset", false);
        }
        if let Some(view) = crate::catalogue::find(entry.view_ref()).filter(|v| !v.label.is_empty()) {
            detail_tag(ui, kit, view.label, false);
        }
    });
    if let Some(why) = why {
        ui.add_space(c.popover_pad);
        ui.add(egui::Label::new(kit.text(why, TypeRole::Label, c.negative_ink)).wrap());
    }
    let remaining = (ui.available_height() - c.catalogue_control_height).max(c.catalogue_pad);
    ui.add_space(remaining);
    let can = why.is_none();
    let (btn_rect, btn_resp) = ui.allocate_exact_size(Vec2::new(avail_w, c.catalogue_control_height), if can { Sense::click() } else { Sense::hover() });
    btn_resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, can, ADD));
    let alpha = if can { 1.0 } else { c.disabled_opacity };
    let radius = kit.radius(c.chip_radius);
    ui.painter().rect_filled(btn_rect, radius, kit.ink(c.primary_band).gamma_multiply(alpha));
    if btn_resp.has_focus() {
        ui.painter().rect_stroke(btn_rect, radius, Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Outside);
    }
    let ink = kit.ink(c.primary_ink).gamma_multiply(alpha);
    let text_galley = ui.painter().layout_no_wrap("Add to Page".to_owned(), kit.font(c.button_font), ink);
    let total_w = c.popover_icon_slot + c.popover_gap + text_galley.size().x;
    let start_x = btn_rect.center().x - f32::midpoint(total_w, 0.0);
    icons::paint(ui.painter(), egui::Rect::from_center_size(egui::pos2(start_x + f32::midpoint(c.popover_icon_slot, 0.0), btn_rect.center().y), Vec2::splat(c.popover_icon_slot)), Icon::Plus, ink);
    ui.painter().galley(egui::pos2(start_x + c.popover_icon_slot + c.popover_gap, btn_rect.center().y - f32::midpoint(text_galley.size().y, 0.0)), text_galley, ink);
    if can && btn_resp.clicked() {
        acts.push(pages(entry.add_event()));
    }
}

fn detail_tag(ui: &mut Ui, kit: &Kit, text: &str, dot: bool) {
    let c = &kit.c;
    let galley = ui.painter().layout_no_wrap(text.to_owned(), kit.font(TypeRole::Label), kit.ink(c.overlay_quiet_ink));
    let dot_step = c.tag_dot_size + c.popover_gap;
    let w = (c.tag_pad_x + c.tag_pad_x + galley.size().x + if dot { dot_step } else { 0.0 }).ceil();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, c.tag_height), Sense::hover());
    ui.painter().rect_filled(rect, kit.radius(c.round_radius), kit.ink(c.row_hover_band));
    let mut x = rect.left() + c.tag_pad_x;
    if dot {
        let dot_rect = egui::Rect::from_center_size(egui::pos2(x + f32::midpoint(c.tag_dot_size, 0.0), rect.center().y), Vec2::splat(c.tag_dot_size));
        let dot_radius = CornerRadius::same(c.tooltip_swatch_radius.round().clamp(0.0, f32::from(u8::MAX)) as u8);
        ui.painter().rect_filled(dot_rect, dot_radius, kit.ink(c.primary_band));
        x += dot_step;
    }
    ui.painter().galley(egui::pos2(x, rect.center().y - f32::midpoint(galley.size().y, 0.0)), galley, kit.ink(c.overlay_quiet_ink));
}

fn control_anchor(c: &scene_style::ChromeStyle, spot: &Spot, popover: Popover, bar: f32) -> AnchorRect {
    let fallback = egui::Rect::from_min_size(
        egui::pos2(spot.rect.right() - c.popover_action_size - c.popover_gap, spot.rect.top() + f32::midpoint(bar - c.popover_action_size, 0.0)),
        Vec2::splat(c.popover_action_size),
    );
    let rect = match popover {
        Popover::Settings => spot.controls.menu,
        Popover::Countries => spot.controls.country.or(spot.controls.menu),
        Popover::Time => spot.controls.time.or(spot.controls.menu),
        Popover::View => spot.controls.view_menu.or(spot.controls.menu),
        Popover::Measure => spot.controls.measure.or(spot.controls.menu),
    }
    .unwrap_or(fallback);
    AnchorRect::of(rect)
}

#[expect(clippy::too_many_arguments, reason = "per-control widget popover renders one placement anchored to its header control")]
fn widget_popover(ctx: &egui::Context, kit: &Kit, app: &App, spot: &Spot, placement: &Placement, popover: Popover, chooser: &CountryChooser<'_>, acts: &mut Vec<Act>) {
    let kit = &kit.compact();
    let c = &kit.c;
    let id = placement.id;
    let shown = app.pages().catalogue().view(&placement.view);
    let has_rows = shown.is_some_and(|entry| app_state::layout::Catalogue::shown(entry, &placement.options).iter().any(|option| matches!(option.kind, OptionKind::Row { .. } | OptionKind::Rows { .. })));
    let label_kind = if popover == Popover::Countries && has_rows { CHOICES } else { popover_name(popover) };
    let accessible_label = format!("{} · {label_kind}", spot.title);
    let anchor = control_anchor(c, spot, popover, kit.bar);
    let pop_id = Id::new(("widget popover", id.0, popover as u8));
    let base = PopoverConfig::new(pop_id, anchor, &accessible_label).align(PopoverAlign::End).padding(Vec2::splat(c.widget_menu_pad));
    let config = match popover {
        Popover::Settings => base.width(c.widget_settings_width),
        Popover::View => base.min_width(c.widget_menu_min_width),
        Popover::Countries => base.width(c.widget_countries_width),
        Popover::Time => match (placement.time, shown) {
            (TimeMode::Range { .. }, Some(entry)) if entry.times.contains(&TimeKind::Range) => base.width(c.time_popover_width),
            _ => base.min_width(c.widget_menu_min_width),
        },
        Popover::Measure if crate::catalogue::measure(&placement.view).is_none() && crate::catalogue::header_rows(&placement.view).is_some() => base.align(PopoverAlign::Start).width(c.widget_countries_width),
        Popover::Measure => base.align(PopoverAlign::Start).min_width(c.widget_menu_min_width),
    };
    let out = crate::menu::popover(ctx, kit, config, |m| {
        let Some(entry) = shown else {
            let head = m.heading(popover_name(popover), PopoverHeadingActions { reset: None, delete: editing(app).is_some().then_some(REMOVE), close: CLOSE });
            if head.delete {
                acts.push(pages(PagesEvent::Remove(id)));
                m.scope.close();
            } else if head.close {
                m.scope.close();
            }
            m.note(&app_state::layout::not_installed(&placement.view.kind));
            return;
        };
        let set = |change: Change| frames(FramesEvent::Set(id, change));
        match popover {
            Popover::Settings => settings(m, app, placement, entry, chooser, spot.table.as_ref(), &folded(spot, placement), acts, &set),
            Popover::View => view_menu(m, placement, acts, &set),
            Popover::Countries => countries(m, placement, entry, chooser, acts, &set),
            Popover::Time => time(m, app, placement, entry, acts, &set),
            Popover::Measure if crate::catalogue::measure(&placement.view).is_none() => header_rows_menu(m, placement, chooser, acts, &set),
            Popover::Measure => measure_menu(m, placement, acts, &set),
        }
    });
    if popover != Popover::Settings && ctx.input(|input| input.key_pressed(egui::Key::F10) && input.modifiers.shift) {
        acts.push(frames(FramesEvent::Open(id, Popover::Settings)));
    } else if out.closed {
        acts.push(frames(FramesEvent::Close));
    }
}

#[derive(Clone, Copy)]
enum IconAction {
    Settings,
    Remove,
}

fn icon_menu_entries(can_remove: bool) -> Vec<(IconAction, MenuItem<'static>)> {
    let mut entries = vec![(IconAction::Settings, MenuItem::new(crate::shell::WIDGET_SETTINGS).icon(Icon::Settings))];
    if can_remove {
        entries.push((IconAction::Remove, MenuItem::new(REMOVE).icon(Icon::Trash).danger(true)));
    }
    entries
}

fn icon_context_menu(ctx: &egui::Context, kit: &Kit, app: &App, menu: &IconMenu, acts: &mut Vec<Act>) {
    let can_remove = editing(app).is_some();
    let (actions, items): (Vec<IconAction>, Vec<MenuItem<'_>>) = icon_menu_entries(can_remove).into_iter().unzip();
    let out = kit_ui::context_menu(ctx, kit, Id::new(("widget icon menu", menu.placement.0)), AnchorRect::at(menu.anchor), &format!("{} icon", menu.title), &items);
    if let Some(action) = out.chosen.and_then(|at| actions.get(at).copied()) {
        match action {
            IconAction::Settings => acts.push(frames(FramesEvent::Open(menu.placement, Popover::Settings))),
            IconAction::Remove if can_remove => acts.push(pages(PagesEvent::Remove(menu.placement))),
            IconAction::Remove => {}
        }
    }
    if out.closed {
        acts.push(Act::CloseIconMenu);
    }
}

fn header_tooltips(ctx: &egui::Context, kit: &Kit, app: &App, spots: &[Spot], chooser: &CountryChooser<'_>, pointer: Option<egui::Pos2>) {
    let Some(pointer) = pointer.or_else(|| ctx.pointer_hover_pos()) else { return };
    for spot in spots {
        if let Some(rect) = spot.controls.time.filter(|rect| rect.contains(pointer)) {
            let text = time_tooltip_text(app, spot);
            kit_ui::text_tooltip(ctx, kit, Id::new(("header tip", spot.placement.0, "time")), &text, rect, false);
            return;
        }
        if let Some(rect) = spot.controls.menu.filter(|rect| rect.contains(pointer)) {
            kit_ui::text_tooltip(ctx, kit, Id::new(("header tip", spot.placement.0, "menu")), "Widget Settings", rect, false);
            return;
        }
        if let Some(rect) = spot.controls.country.filter(|rect| rect.contains(pointer)) {
            let label = country_tooltip_text(kit, app, spot, chooser);
            if let Some(label) = label {
                kit_ui::text_tooltip(ctx, kit, Id::new(("header tip", spot.placement.0, "country")), &label, rect, false);
                return;
            }
        }
        if let Some(rect) = spot.controls.view_menu.filter(|rect| rect.contains(pointer)) {
            let label = spot.controls.view_label.as_deref().unwrap_or("Switch View");
            kit_ui::text_tooltip(ctx, kit, Id::new(("header tip", spot.placement.0, "view")), label, rect, false);
            return;
        }
    }
}

fn country_tooltip_text(kit: &Kit, app: &App, spot: &Spot, chooser: &CountryChooser<'_>) -> Option<String> {
    if let Some(placement) = app.pages().placement(spot.placement)
        && let Some(entry) = app.pages().catalogue().view(&placement.view)
        && let Some(option) = entry.options.iter().find(|opt| opt.kind == OptionKind::Countries)
        && let Some(OptionValue::Countries(tags)) = placement.options.get(&option.name)
        && tags.len() > 1
    {
        let limit = kit.c.country_tooltip_names_count as usize;
        let names: Vec<String> = tags
            .iter()
            .take(limit)
            .map(|tag| {
                chooser
                    .list
                    .iter()
                    .find(|c| c.tag == *tag)
                    .and_then(|c| c.display_name().map(str::to_owned))
                    .unwrap_or_else(|| tag.clone())
            })
            .collect();
        let rest = tags.len().saturating_sub(limit);
        return Some(if rest > 0 { format!("{} and {rest} more", names.join(", ")) } else { names.join(", ") });
    }
    spot.controls.country_label.clone()
}

fn time_tooltip_text(app: &App, spot: &Spot) -> String {
    let placed = app.pages().placement(spot.placement);
    let mode = placed.map(|p| p.time);
    let read = placed.and_then(|p| app.read_by(p.reads));
    let extent = read.map(|(branch, _)| branch.extent);
    match mode {
        Some(TimeMode::Follow) => match read.and_then(|(_, now)| now) {
            Some(hour) => format!("Live · {}", widget_core::date::format_date_time(hour)),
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

fn measure_menu(m: &mut Menu<'_>, placement: &Placement, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    let Some(spec) = crate::catalogue::measure(&placement.view) else { return };
    m.caption(views::MEASURE);
    let current = match (placement.options.get(spec.name), spec.kind.plain()) {
        (Some(OptionValue::Choice(chosen)), _) => chosen.clone(),
        (_, views::OptionKind::Choice { default, .. }) => default.to_owned(),
        _ => String::new(),
    };
    let mut enabled_ids = Vec::new();
    let mut focus_target = None;
    let (offered, unoffered): (Vec<(&str, &str)>, Vec<(&str, &str)>) = crate::catalogue::labelled(&placement.view, spec.name).into_iter().partition(|(name, _)| crate::catalogue::unoffered(&placement.view, name).is_none());
    for (name, label) in offered {
        let checked = name == current;
        let response = m.item(&MenuItem::new(label).checked(checked).reserve_icon_slot(false));
        enabled_ids.push(response.id);
        if focus_target.is_none() || checked {
            focus_target = Some(response.clone());
        }
        if response.clicked() {
            if !checked {
                acts.push(set(Change::Option(spec.name.to_owned(), OptionValue::Choice(name.to_owned()))));
            }
            m.scope.close();
        }
    }
    if !unoffered.is_empty() {
        m.separator();
    }
    for (name, label) in unoffered {
        let hint = crate::catalogue::unoffered(&placement.view, name).unwrap_or_default();
        m.item(&MenuItem::new(label).hint(hint).disabled(true).checked(name == current).reserve_icon_slot(false));
    }
    if let Some(target) = focus_target {
        m.scope.autofocus(&target);
    }
    kit_ui::menu_keys(&m.ctx(), &enabled_ids);
}

fn header_rows_menu(m: &mut Menu<'_>, placement: &Placement, chooser: &CountryChooser<'_>, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    use crate::components::picker::{self, PickerAction, PickerConfig, PickerEntry};
    let Some((spec, many)) = crate::catalogue::header_rows(&placement.view) else { return };
    let Some(choices) = spec.kind.choices() else { return };
    let chosen: Vec<&str> = match placement.options.get(spec.name) {
        Some(OptionValue::Rows(keys)) => keys.iter().map(String::as_str).collect(),
        _ => Vec::new(),
    };
    let (listed, error) = match chooser.listed(placement.id, spec.name) {
        Some(Ok(listed)) => (listed.as_ref(), None),
        Some(Err(why)) => (&[][..], Some(why.as_str())),
        None => (&[][..], Some(NOT_READ_YET)),
    };
    let every = choices.every.map_or(spec.label, |(every, _)| every);
    let labels: Vec<std::borrow::Cow<'_, str>> = listed.iter().map(named).collect();
    let rows: Vec<(&views::choices::Listed, &str)> = listed.iter().zip(labels.iter().map(AsRef::as_ref)).collect();
    let mut entries: Vec<PickerEntry<'_>> = Vec::with_capacity(rows.len() + 1);
    entries.push(picker::unset_entry(every, Icon::Layers, chosen.is_empty()));
    for (row, label) in chosen_first(&rows, &chosen, |(row, _)| row.key.as_str()) {
        entries.push(row_entry(row, label, chosen.contains(&row.key.as_str())));
    }
    let gone: Vec<String> = if listed.is_empty() { Vec::new() } else { chosen.iter().filter(|&&key| !listed.iter().any(|row| row.key == key)).map(|key| format!("{}.", views::choices::absent(spec, &[key]))).collect() };
    let head = chosen_head(many, chosen.len());
    let c = m.kit.c;
    let action = picker::picker(
        m,
        PickerConfig {
            id: Id::new(("header rows", placement.id.0, spec.name)),
            search_label: choices.find,
            search_placeholder: choices.find,
            max_height: c.picker_row_height * c.picker_shown_rows_count as f32,
            multi: true,
            loading: false,
            error,
            empty_message: NOTHING_TO_CHOOSE,
            no_match: &|query| format!("{query} isn’t among the choices at this hour."),
            gone: &gone,
            autofocus_search: true,
            retry: false,
            head: Some(&head),
        },
        &entries,
    );
    if let Some(action) = action.filter(|action| !matches!(action, PickerAction::Retry)) {
        acts.push(set(Change::Option(spec.name.to_owned(), apply_picker_action(action, true, &chosen, OptionValue::Row, OptionValue::Rows))));
    }
}

fn row_entry<'a>(row: &'a views::choices::Listed, label: &'a str, selected: bool) -> crate::components::picker::PickerEntry<'a> {
    crate::components::picker::PickerEntry {
        key: row.key.as_str(),
        name: Some(label),
        name_missing: None,
        tag: None,
        accessible: std::borrow::Cow::Borrowed(label),
        search: format!("{} {}", label.to_lowercase(), row.key.to_lowercase()),
        art: row.art.as_ref().map(|art| &art.handle),
        leading_icon: None,
        selected,
        is_unset: false,
    }
}

fn view_menu(m: &mut Menu<'_>, placement: &Placement, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    m.caption(popover_name(Popover::View));
    let mut enabled_ids = Vec::new();
    let mut focus_target = None;
    for (other, label, icon) in own_views(&placement.view.kind) {
        let checked = other == placement.view;
        let response = m.item(&MenuItem::new(&label).icon(icon).checked(checked));
        enabled_ids.push(response.id);
        if focus_target.is_none() || checked {
            focus_target = Some(response.clone());
        }
        if response.clicked() {
            if other != placement.view {
                acts.push(set(Change::View(other)));
            }
            m.scope.close();
        }
    }
    if let Some(target) = focus_target {
        m.scope.autofocus(&target);
    }
    kit_ui::menu_keys(&m.ctx(), &enabled_ids);
}

pub const DATA: &str = "Data";
pub const SHOW: &str = "Show";
pub const CHART: &str = "Chart";
pub const WIDGET: &str = "Widget";
pub const PERCENT: &str = "%";

fn in_settings(view: &ViewRef, option: &OptionEntry) -> bool {
    let measured = crate::catalogue::measure(view).is_some_and(|spec| spec.name == option.name) || crate::catalogue::header_rows(view).is_some_and(|(spec, _)| spec.name == option.name);
    !measured && option.name != views::common::TOP.name && option.name != views::chart::WINDOW.name && !matches!(option.kind, OptionKind::Country | OptionKind::Countries)
}

fn in_chart(option: &OptionEntry) -> bool {
    views::chart::CHART.contains(&option.name.as_str()) || views::table::LOOK.contains(&option.name.as_str())
}

pub(crate) fn setting_row<R>(m: &mut Menu<'_>, label: &str, add: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    let c = m.kit.c;
    let style = taffy::Style { min_size: taffy::Size { width: taffy::prelude::auto(), height: taffy::prelude::length(c.row_height) }, padding: build::pad(c.menu_row_pad_x, 0.0), ..build::row(c.menu_row_gap) };
    m.boxed(style, |m| {
        m.label(label, TypeRole::Body, c.overlay_ink, false);
        add(m)
    })
}

fn sub_popover<R>(m: &mut Menu<'_>, config: PopoverConfig<'_>, add: impl FnOnce(&mut Menu<'_>) -> R) -> Option<R> {
    let (ctx, kit) = (m.ctx(), m.kit.clone());
    let id = config.id;
    let sub = crate::menu::popover(&ctx, &kit, config, add);
    if ctx.input(|input| input.pointer.interact_pos().is_some_and(|at| sub.rect.contains(at))) {
        m.scope.keep_open();
    }
    if sub.closed {
        if sub.close_reason == Some(kit_ui::CloseReason::Escape) {
            m.scope.consume_escape();
        }
        kit_ui::popover_close(&ctx, id, false);
    }
    Some(sub.inner)
}

fn folded(spot: &Spot, placement: &Placement) -> Vec<Popover> {
    let measured = crate::catalogue::measure_label(&placement.view, &placement.options).is_some() || crate::catalogue::header_rows_label(&placement.view, &placement.options, |_| None).is_some();
    let switched = own_views(&placement.view.kind).len() > 1;
    let header_drawn = spot.controls.menu.is_some();
    [(measured && spot.controls.measure.is_none(), Popover::Measure), (switched && spot.controls.view_menu.is_none(), Popover::View)]
        .into_iter()
        .filter_map(|(folded, popover)| (header_drawn && folded).then_some(popover))
        .collect()
}

fn folded_rows(m: &mut Menu<'_>, placement: &Placement, folded: &[Popover], acts: &mut Vec<Act>) {
    for &popover in folded {
        let (current, icon) = match popover {
            Popover::Measure => (crate::catalogue::measure_label(&placement.view, &placement.options).map(str::to_owned).or_else(|| crate::catalogue::header_rows_label(&placement.view, &placement.options, |_| None)), Icon::Sliders),
            Popover::View => own_views(&placement.view.kind).into_iter().find(|(view, ..)| *view == placement.view).map_or((None, Icon::Layers), |(_, label, icon)| (Some(label), icon)),
            Popover::Settings | Popover::Countries | Popover::Time => continue,
        };
        let item = MenuItem::new(popover_name(popover)).icon(icon);
        let item = match current.as_deref() {
            Some(current) => item.hint(current),
            None => item,
        };
        if m.item(&item).clicked() {
            acts.push(frames(FramesEvent::Open(placement.id, popover)));
        }
    }
    if !folded.is_empty() {
        m.separator();
    }
}

#[expect(clippy::too_many_arguments, reason = "settings popover writes a placement's data options and its widget options")]
fn settings(m: &mut Menu<'_>, app: &App, placement: &Placement, entry: &ViewEntry, chooser: &CountryChooser<'_>, table: Option<&widget_table::Menu>, folded: &[Popover], acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    let c = m.kit.c;
    let id = placement.id;
    let title = placement.title.clone().unwrap_or_else(|| entry.title.clone());
    let head = m.heading(&title, PopoverHeadingActions { reset: Some(RESET_WIDGET), delete: editing(app).is_some().then_some(REMOVE), close: CLOSE });
    if head.reset {
        acts.push(Act::app(AppEvent::ResetWidget(id)));
    }
    if head.delete {
        acts.push(pages(PagesEvent::Remove(id)));
        m.scope.close();
    }
    if head.close {
        m.scope.close();
    }
    m.separator();
    folded_rows(m, placement, folded, acts);
    let (chart, data): (Vec<&OptionEntry>, Vec<&OptionEntry>) = app_state::layout::Catalogue::shown(entry, &placement.options).into_iter().filter(|option| in_settings(&placement.view, option)).partition(|option| in_chart(option));
    let (show, data): (Vec<&OptionEntry>, Vec<&OptionEntry>) = data.into_iter().partition(|option| views::table::SHOW.contains(&option.name.as_str()));
    if !show.is_empty() {
        m.caption(SHOW);
    }
    for option in show {
        if let Some(value) = option_control(m, &placement.view, option, placement.options.get(&option.name)) {
            acts.push(set(Change::Option(option.name.clone(), value)));
        }
    }
    if !data.is_empty() {
        m.caption(DATA);
    }
    for option in data {
        let next = match option.kind {
            OptionKind::Row { unset } | OptionKind::Rows { unset } => rows_option(m, placement, option, unset, chooser),
            _ => option_control(m, &placement.view, option, placement.options.get(&option.name)),
        };
        if let Some(value) = next {
            acts.push(set(Change::Option(option.name.clone(), value)));
        }
    }
    match table {
        Some(menu) => {
            crate::table_menu::columns(m, menu, acts, set);
            crate::table_menu::table(m, menu, acts, set, |m, acts| {
                for option in &chart {
                    if let Some(value) = option_control(m, &placement.view, option, placement.options.get(&option.name)) {
                        acts.push(set(Change::Option(option.name.clone(), value)));
                    }
                }
            });
        }
        None => {
            if !chart.is_empty() {
                m.separator();
                m.caption(CHART);
            }
            for option in chart {
                if let Some(value) = option_control(m, &placement.view, option, placement.options.get(&option.name)) {
                    acts.push(set(Change::Option(option.name.clone(), value)));
                }
            }
        }
    }
    m.separator();
    m.caption(WIDGET);
    let ctx = m.ctx();
    let field_id = Id::new(("title", id.0));
    let mut named = drafted(&ctx, field_id, placement.title.clone().unwrap_or_default());
    let field = setting_row(m, TITLE, |m| m.field(field_id, &mut named, TITLE, "", None));
    keep(&ctx, field_id, &named);
    let given = (!named.trim().is_empty()).then(|| named.trim().to_owned());
    if field.lost_focus() && given != placement.title {
        acts.push(set(Change::Title(given)));
    }
    campaign_field(m, app, placement, acts, set);
    if let Some(zoom) = zoom_row(m, placement) {
        acts.push(set(Change::Zoom(zoom)));
    }
    m.separator();
    let buttons = Id::new(("widget buttons", id.0));
    let (export, add_below_btn) = m.boxed(taffy::Style { padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), ..build::row(c.popover_gap) }, |m| {
        let export = editing(app).is_none().then(|| m.button_as(buttons.with("export"), Kind::Secondary, Size::Small, Some(Icon::Upload), crate::export::dialog::EXPORT_WIDGET, true));
        (export, m.button_as(buttons.with("below"), Kind::Quiet, Size::Small, Some(Icon::Plus), ADD_BELOW, true))
    });
    if export.is_some_and(|button| button.clicked()) {
        acts.push(Act::app(AppEvent::ExportOf(app_state::export::Target::Widget(app.pages().shown().clone(), id))));
        m.scope.close();
    }
    let add_below_id = Id::new(("add below menu", id.0));
    if add_below_btn.clicked() {
        kit_ui::popover_toggle(&ctx, add_below_id, Some(add_below_btn.id));
    }
    if kit_ui::popover_is_open(&ctx, add_below_id) {
        let sub_config = PopoverConfig::new(add_below_id, AnchorRect::of(add_below_btn.rect), ADD_BELOW).align(PopoverAlign::Start).min_width(c.widget_menu_min_width).max_height(c.sub_popover_max_height).padding(Vec2::splat(c.widget_menu_pad)).opener(Some(add_below_btn.id));
        sub_popover(m, sub_config, |s| {
            s.scroll(add_below_id.with("scroll"), c.sub_popover_scroll_height, |s| {
                for other in &app.pages().catalogue().views {
                    if s.item(&MenuItem::new(&view_name(other)).icon(crate::catalogue::icon(&other.view))).clicked() {
                        acts.push(pages(PagesEvent::AddBelow { source: id, view: other.view.clone() }));
                        s.scope.close();
                    }
                }
            });
        });
    }
}

fn zoom_row(m: &mut Menu<'_>, placement: &Placement) -> Option<u16> {
    let c = m.kit.c;
    let zoom = placement.zoom;
    let range = app_state::layout::ZOOMS;
    let mut value = f64::from(zoom);
    let slider = setting_row(m, ZOOM, |m| {
        let slider = m.slider(Id::new(("zoom", placement.id.0)), &mut value, f64::from(*range.start())..=f64::from(*range.end()), 1.0, c.widget_slider_width, ZOOM);
        m.boxed(taffy::Style { size: taffy::Size { width: taffy::prelude::length(c.widget_readout_width), height: taffy::prelude::auto() }, justify_content: taffy::JustifyContent::FLEX_END, ..build::row(0.0) }, |m| m.text(&format!("{zoom}{PERCENT}"), TypeRole::Ui, c.overlay_quiet_ink));
        slider
    });
    let next = value.round() as u16;
    (slider.changed() && next != zoom).then_some(next)
}

pub const CHOSEN: &str = "Chosen";

pub fn chosen_head(label: &str, chosen: usize) -> String {
    if chosen == 0 { label.to_owned() } else { format!("{label} \u{b7} {chosen} {CHOSEN}") }
}

pub fn chosen_first<'a, T>(rows: &'a [T], chosen: &[&str], key: impl Fn(&T) -> &str) -> Vec<&'a T> {
    let mut ordered: Vec<&T> = chosen.iter().filter_map(|want| rows.iter().find(|row| key(row) == *want)).collect();
    ordered.extend(rows.iter().filter(|row| !chosen.contains(&key(row))));
    ordered
}

fn rows_option(m: &mut Menu<'_>, placement: &Placement, option: &OptionEntry, unset: app_state::layout::Unset, chooser: &CountryChooser<'_>) -> Option<OptionValue> {
    use crate::components::picker::{self, PickerConfig, PickerEntry};
    let c = m.kit.c;
    let (spec, choices) = crate::catalogue::choices(&placement.view, &option.name)?;
    let multi = matches!(option.kind, OptionKind::Rows { .. });
    let chosen: Vec<&str> = match placement.options.get(&option.name) {
        Some(OptionValue::Row(Some(key))) => vec![key.as_str()],
        Some(OptionValue::Rows(keys)) => keys.iter().map(String::as_str).collect(),
        _ => Vec::new(),
    };
    let (listed, error) = match chooser.listed(placement.id, &option.name) {
        Some(Ok(listed)) => (listed.as_ref(), None),
        Some(Err(why)) => (&[][..], Some(why.as_str())),
        None => (&[][..], Some(NOT_READ_YET)),
    };
    let label_of = |key: &str| listed.iter().find(|row| row.key == key).map_or_else(|| key.to_owned(), |row| named(row).into_owned());
    let unset_label = match (choices.every, multi, unset) {
        (Some((every, _)), ..) => every.to_owned(),
        (None, true, _) => CLEAR_COUNTRIES.to_owned(),
        (None, false, app_state::layout::Unset::Follow) => automatic(&placement.view, &option.name).map_or_else(|| unset_summary(unset, &option.label), str::to_owned),
        (None, false, _) => CLEAR_COUNTRY.to_owned(),
    };
    let summary = match chosen.as_slice() {
        [] => choices.every.map_or_else(|| automatic(&placement.view, &option.name).map_or_else(|| unset_summary(unset, &option.label), str::to_owned), |(_, all)| all.to_owned()),
        [one] => label_of(one),
        many => format!("{} {CHOSEN}", many.len()),
    };
    let menu_id = Id::new(("rows menu", placement.id.0, option.name.as_str()));
    let button = setting_row(m, &option.label, |m| m.button_as(menu_id.with("button"), Kind::Secondary, Size::Small, None, &summary, true));
    button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("{}: {summary}", option.label)));
    let ctx = m.ctx();
    if button.clicked() {
        kit_ui::popover_toggle(&ctx, menu_id, Some(button.id));
    }
    if !kit_ui::popover_is_open(&ctx, menu_id) {
        return None;
    }
    let labels: Vec<std::borrow::Cow<'_, str>> = listed.iter().map(named).collect();
    let rows: Vec<(&views::choices::Listed, &str)> = listed.iter().zip(labels.iter().map(AsRef::as_ref)).collect();
    let mut entries: Vec<PickerEntry<'_>> = Vec::with_capacity(rows.len() + 1);
    entries.push(picker::unset_entry(&unset_label, Icon::Globe, chosen.is_empty()));
    for (row, label) in chosen_first(&rows, &chosen, |(row, _)| row.key.as_str()) {
        let selected = chosen.contains(&row.key.as_str());
        if chooser.offered(placement.id, &option.name, row, selected) {
            entries.push(row_entry(row, label, selected));
        }
    }
    let gone: Vec<String> = if listed.is_empty() { Vec::new() } else { chosen.iter().filter(|&&key| !listed.iter().any(|row| row.key == key)).map(|key| format!("{}.", views::choices::absent(spec, &[key]))).collect() };
    let head = chosen_head(&option.label, chosen.len());
    let config = PopoverConfig::new(menu_id, AnchorRect::of(button.rect), &option.label).align(PopoverAlign::End).width(c.widget_countries_width).padding(Vec2::splat(c.widget_menu_pad)).opener(Some(button.id));
    sub_popover(m, config, |s| {
        let action = picker::picker(
            s,
            PickerConfig {
                id: menu_id.with("picker"),
                search_label: choices.find,
                search_placeholder: choices.find,
                max_height: c.picker_row_height * c.picker_shown_rows_count as f32,
                multi,
                loading: false,
                error,
                empty_message: NOTHING_TO_CHOOSE,
                no_match: &|query| format!("{query} isn’t among the choices at this hour."),
                gone: &gone,
                autofocus_search: true,
                retry: false,
                head: Some(&head),
            },
            &entries,
        );
        let action = action.filter(|action| !matches!(action, crate::components::picker::PickerAction::Retry))?;
        if !multi {
            s.scope.close();
        }
        Some(apply_picker_action(action, multi, &chosen, OptionValue::Row, OptionValue::Rows))
    })
    .flatten()
}

pub fn option_control(m: &mut Menu<'_>, view: &ViewRef, option: &OptionEntry, value: Option<&OptionValue>) -> Option<OptionValue> {
    match &option.kind {
        OptionKind::Choice { choices, default } => {
            let labelled = crate::catalogue::labelled(view, &option.name);
            let shown: Vec<(&str, &str)> = choices.iter().map(|name| (name.as_str(), labelled.iter().find(|(known, _)| known == name).map_or(name.as_str(), |(_, label)| *label))).collect();
            choice_option(m, &option.label, &shown, default, value)
        }
        OptionKind::Toggle { default } => toggle_option(m, &option.label, *default, value),
        OptionKind::Count { min, max, default } => {
            m.caption(&option.label);
            count_option(m, &option.label, *min, *max, *default, value)
        }
        OptionKind::Number { min, max } => {
            m.caption(&option.label);
            number_option(m, &option.label, *min..=*max, value)
        }
        OptionKind::Country | OptionKind::Countries | OptionKind::Row { .. } | OptionKind::Rows { .. } => None,
    }
}

fn automatic(view: &ViewRef, option: &str) -> Option<&'static str> {
    match crate::catalogue::choices(view, option)?.1.unset {
        views::Unset::Scoped(views::Scoped { follow: Some(_), automatic, .. }) => Some(automatic),
        _ => None,
    }
}

fn unset_summary(unset: app_state::layout::Unset, label: &str) -> String {
    match unset {
        app_state::layout::Unset::Follow => format!("{FOLLOW_HEADER}’s {}", label.to_lowercase()),
        app_state::layout::Unset::Choose => "None".to_owned(),
        app_state::layout::Unset::Every => "All".to_owned(),
    }
}

fn padded<R>(m: &mut Menu<'_>, add: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    let c = m.kit.c;
    m.boxed(taffy::Style { padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), ..build::column(c.menu_item_gap) }, add)
}

fn choice_option(m: &mut Menu<'_>, label: &str, choices: &[(&str, &str)], default: &str, value: Option<&OptionValue>) -> Option<OptionValue> {
    let current = match value {
        Some(OptionValue::Choice(choice)) => choice.as_str(),
        _ => default,
    };
    let labels: Vec<&str> = choices.iter().map(|(_, shown)| *shown).collect();
    let menu_id = Id::new(("choice menu", label));
    if choices.len() <= m.kit.c.popover_inline_view_count as usize && seg_fits(m, &labels) {
        m.caption(label);
        let at = choices.iter().position(|(name, _)| *name == current);
        let picked = padded(m, |m| m.named(menu_id, egui::accesskit::Role::Group, label, |m| m.segments(menu_id, &labels, &[], at, true)));
        return picked.and_then(|chosen| choices.get(chosen)).filter(|(name, _)| *name != current).map(|(name, _)| OptionValue::Choice((*name).to_owned()));
    }
    let shown = choices.iter().find(|(name, _)| *name == current).map_or(current, |(_, shown)| *shown);
    let button = setting_row(m, label, |m| m.button_as(menu_id.with("button"), Kind::Secondary, Size::Small, None, shown, true));
    button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("{label}: {shown}")));
    let ctx = m.ctx();
    if button.clicked() {
        kit_ui::popover_toggle(&ctx, menu_id, Some(button.id));
    }
    if !kit_ui::popover_is_open(&ctx, menu_id) {
        return None;
    }
    let c = m.kit.c;
    let config = PopoverConfig::new(menu_id, AnchorRect::of(button.rect), label).align(PopoverAlign::End).min_width(c.widget_menu_min_width).padding(Vec2::splat(c.widget_menu_pad)).opener(Some(button.id));
    sub_popover(m, config, |s| {
        let mut out = None;
        let mut rows = Vec::new();
        for (name, shown) in choices {
            let checked = *name == current;
            let response = s.item(&MenuItem::new(shown).checked(checked).reserve_icon_slot(false));
            rows.push(response.id);
            if checked {
                s.scope.autofocus(&response);
            }
            if response.clicked() {
                if !checked {
                    out = Some(OptionValue::Choice((*name).to_owned()));
                }
                s.scope.close();
            }
        }
        kit_ui::menu_keys(&s.ctx(), &rows);
        out
    })
    .flatten()
}

fn seg_fits(m: &Menu<'_>, labels: &[&str]) -> bool {
    let c = m.kit.c;
    let count = labels.len().max(1) as f32;
    let inner = c.widget_settings_width - c.widget_menu_pad - c.widget_menu_pad - c.menu_row_pad_x - c.menu_row_pad_x;
    let room = (inner - c.tab_track_pad - c.tab_track_pad - c.tab_gap * (count - 1.0)) / count;
    labels.iter().all(|text| m.width(text, c.tab_font) + c.tab_pad_x + c.tab_pad_x <= room)
}

fn toggle_option(m: &mut Menu<'_>, label: &str, default: bool, value: Option<&OptionValue>) -> Option<OptionValue> {
    let mut on = match value {
        Some(OptionValue::Toggle(on)) => *on,
        _ => default,
    };
    let id = Id::new(("toggle option", label));
    setting_row(m, label, |m| m.switch(id, &mut on, label)).changed().then_some(OptionValue::Toggle(on))
}

fn count_option(m: &mut Menu<'_>, label: &str, min: u32, max: u32, default: Option<u32>, value: Option<&OptionValue>) -> Option<OptionValue> {
    let c = m.kit.c;
    let current = match value {
        Some(OptionValue::Count(count)) => *count,
        _ => default,
    };
    let mut shown = f64::from(current.unwrap_or(min));
    let response = padded(m, |m| {
        m.row(c.menu_row_gap, |m| {
            let slider = m.slider(Id::new(("count option", label)), &mut shown, f64::from(min)..=f64::from(max), 1.0, c.widget_slider_width, label);
            m.text(&(shown.round() as u32).to_string(), TypeRole::Ui, c.overlay_quiet_ink);
            slider
        })
    });
    let next = Some(shown.round() as u32);
    (response.changed() && next != current).then_some(OptionValue::Count(next))
}

pub const NUMBER_UNSET: &str = "Empty fits the data";

fn number_option(m: &mut Menu<'_>, label: &str, range: std::ops::RangeInclusive<i64>, value: Option<&OptionValue>) -> Option<OptionValue> {
    let current = match value {
        Some(OptionValue::Number(number)) => *number,
        _ => None,
    };
    let ctx = m.ctx();
    let id = Id::new(("number option", label));
    let saved = || current.map(|n| n.to_string()).unwrap_or_default();
    let mut text = ctx.data(|data| data.get_temp::<String>(id)).unwrap_or_else(saved);
    let field = padded(m, |m| m.field(id, &mut text, label, NUMBER_UNSET, None));
    let next = if field.lost_focus() { number_entered(&text, &range) } else { None };
    if field.has_focus() {
        ctx.data_mut(|data| data.insert_temp(id, text));
    } else {
        ctx.data_mut(|data| data.remove::<String>(id));
    }
    next.filter(|n| *n != current).map(OptionValue::Number)
}

fn number_entered(text: &str, range: &std::ops::RangeInclusive<i64>) -> Option<Option<i64>> {
    let text = text.trim();
    if text.is_empty() {
        return Some(None);
    }
    text.parse::<i64>().ok().filter(|n| range.contains(n)).map(Some)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MultiMode {
    Top,
    Choose,
    Groups,
}

pub const TOP_COUNTRIES: &str = "Top";
pub const CHOOSE_COUNTRIES: &str = "Choose";
pub const ADD_COUNTRY: &str = "Add Country…";
pub const GROUPS: &str = "Groups";
pub const ALL_COUNTRIES: &str = "All";
pub const EVERY_COUNTRY: &str = "Showing every country in this recording.";
pub const CHOOSE_BY: &str = "Choose Countries By";
pub const MEMBERS: &str = "Members";
const MULTI_MODES: &[(MultiMode, &str)] = &[(MultiMode::Top, TOP_COUNTRIES), (MultiMode::Choose, CHOOSE_COUNTRIES), (MultiMode::Groups, GROUPS)];

fn country_options<'e>(entry: &'e ViewEntry, placement: &Placement) -> impl Iterator<Item = &'e OptionEntry> {
    let header = crate::catalogue::header_rows(&placement.view).map(|(spec, _)| spec.name);
    app_state::layout::Catalogue::shown(entry, &placement.options).into_iter().filter(move |option| matches!(option.kind, OptionKind::Country | OptionKind::Countries | OptionKind::Row { .. } | OptionKind::Rows { .. }) && Some(option.name.as_str()) != header)
}

fn named(row: &views::choices::Listed) -> std::borrow::Cow<'_, str> {
    match &row.group {
        Some(group) => std::borrow::Cow::Owned(format!("{} · {group}", row.label)),
        None => std::borrow::Cow::Borrowed(row.label.as_str()),
    }
}

fn retried(action: &crate::components::picker::PickerAction, acts: &mut Vec<Act>) -> bool {
    let retry = matches!(action, crate::components::picker::PickerAction::Retry);
    if retry {
        acts.push(Act::RetryCountries);
    }
    retry
}

fn apply_picker_action(action: crate::components::picker::PickerAction, multi: bool, chosen: &[&str], one: fn(Option<String>) -> OptionValue, many: fn(Vec<String>) -> OptionValue) -> OptionValue {
    use crate::components::picker::PickerAction;
    match (action, multi) {
        (PickerAction::Unset, false) => one(None),
        (PickerAction::Unset, true) => many(Vec::new()),
        (PickerAction::Choose(key), false) => one(Some(key)),
        (PickerAction::Choose(key), true) => {
            let mut next: Vec<String> = chosen.iter().map(|chosen| (*chosen).to_owned()).collect();
            match next.iter().position(|chosen| *chosen == key) {
                Some(at) => {
                    next.remove(at);
                }
                None => next.push(key),
            }
            many(next)
        }
        (PickerAction::Retry, false) => one(chosen.first().map(|key| (*key).to_owned())),
        (PickerAction::Retry, true) => many(chosen.iter().map(|key| (*key).to_owned()).collect()),
    }
}

fn multi_mode_bar(m: &mut Menu<'_>, placement: &Placement, mode: MultiMode) -> Option<MultiMode> {
    let labels: Vec<&str> = MULTI_MODES.iter().map(|(_, label)| *label).collect();
    let at = MULTI_MODES.iter().position(|(each, _)| *each == mode);
    let id = Id::new(("multi mode", placement.id.0));
    padded(m, |m| m.named(id, egui::accesskit::Role::Group, CHOOSE_BY, |m| m.segments(id, &labels, &[], at, true))).map(|chosen| MULTI_MODES[chosen].0).filter(|chosen| *chosen != mode)
}

fn country_picker_config<'a>(id: Id, max_height: f32, multi: bool, loading: bool, error: Option<&'a str>, gone: &'a [String], autofocus: bool, retry: bool) -> crate::components::picker::PickerConfig<'a> {
    crate::components::picker::PickerConfig {
        id,
        search_label: crate::header::FIND_COUNTRY,
        search_placeholder: crate::header::SEARCH_COUNTRIES,
        max_height,
        multi,
        loading,
        error,
        empty_message: NO_COUNTRIES_HERE,
        no_match: &|query| format!("{query} isn’t in this recording at this date."),
        gone,
        autofocus_search: autofocus,
        head: None,
        retry,
    }
}

pub const NO_COUNTRIES_HERE: &str = "No countries at this date.";

fn top_countries(m: &mut Menu<'_>, placement: &Placement, entry: &ViewEntry, chooser: &CountryChooser<'_>, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    let c = m.kit.c;
    match entry.options.iter().find(|option| option.name == views::common::TOP.name) {
        Some(option) => {
            m.caption(&option.label);
            let current = match (placement.options.get(&option.name), &option.kind) {
                (Some(OptionValue::Count(count)), _) => *count,
                (_, OptionKind::Count { default, .. }) => *default,
                _ => None,
            };
            let counts = crate::catalogue::find(&placement.view).and_then(|view| view.options.iter().find(|spec| spec.name == views::common::TOP.name)).map_or(views::common::TOP_CHOICES, views::common::top_choices);
            let labels: Vec<String> = counts.iter().map(u32::to_string).chain([ALL_COUNTRIES.to_owned()]).collect();
            let shown: Vec<&str> = labels.iter().map(String::as_str).collect();
            let at = match current {
                Some(count) => counts.iter().position(|each| *each == count),
                None => Some(counts.len()),
            };
            let id = Id::new(("top countries", placement.id.0));
            if let Some(chosen) = padded(m, |m| m.named(id, egui::accesskit::Role::Group, &option.label, |m| m.segments(id, &shown, &[], at, true))) {
                let next = counts.get(chosen).copied();
                if next != current {
                    acts.push(set(Change::Option(option.name.clone(), OptionValue::Count(next))));
                }
            }
        }
        None => padded(m, |m| m.note(EVERY_COUNTRY)),
    }
    if let Some(follow) = entry.options.iter().find(|option| option.kind == OptionKind::Country && option.name == views::common::FOLLOW.name) {
        always_show(m, placement, follow, chooser, acts, set);
    }
    let ranked = crate::catalogue::measure_label(&placement.view, &placement.options).map_or_else(|| RANKED.to_owned(), |measure| format!("{RANKED_BY} {} {ON_THE_DATE}", measure.to_lowercase()));
    m.boxed(taffy::Style { padding: build::pad(c.menu_row_pad_x, c.popover_compact_pad), ..build::column(0.0) }, |m| m.note(&ranked));
}

pub const RANKED: &str = "Ranked on the playback date.";
pub const RANKED_BY: &str = "Ranked By";
pub const ON_THE_DATE: &str = "on the playback date.";

fn always_show(m: &mut Menu<'_>, placement: &Placement, follow: &OptionEntry, chooser: &CountryChooser<'_>, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    use crate::components::picker;
    let c = m.kit.c;
    let ctx = m.ctx();
    let expanded_key = Id::new(("follow expanded", placement.id.0));
    let mut expanded = ctx.data(|data| data.get_temp::<bool>(expanded_key)).unwrap_or(false);
    let name = |tag: &str| chooser.list.iter().find(|country| country.tag == tag).and_then(crate::header::Country::display_name).unwrap_or(tag).to_owned();
    let followed_name = chooser.shown.map(name);
    let current = placement.options.get(&follow.name);
    let fixed = match current {
        Some(OptionValue::Country(Some(tag))) => Some(tag.as_str()),
        _ => None,
    };
    let following = matches!(current, None | Some(OptionValue::Country(None)));
    let (icon, current_label) = match current {
        Some(OptionValue::NoCountry) => (Some(Icon::Minus), NONE.to_owned()),
        _ if following => (Some(Icon::Target), followed_name.clone().unwrap_or_else(|| FOLLOWED_COUNTRY.to_owned())),
        _ => (None, fixed.map(name).unwrap_or_default()),
    };
    let ids = Id::new(("always show", placement.id.0));
    m.caption(&follow.label);
    let unfollowed = following && followed_name.is_none();
    if padded(m, |m| {
        let clicked = m.button_as(ids.with("pick"), Kind::Secondary, Size::Small, icon, &current_label, true).clicked();
        if unfollowed {
            m.note(NO_COUNTRY_FOLLOWED);
        }
        clicked
    }) {
        expanded = !expanded;
    }
    if expanded {
        let chosen: Vec<&str> = fixed.into_iter().collect();
        let (pending, error) = picker::countries_status(&ctx);
        let entries: Vec<_> = [picker::unset_entry(FOLLOWED_COUNTRY, Icon::Target, following), picker::pinned_entry(NONE_KEY, NONE, Icon::Minus, current == Some(&OptionValue::NoCountry))]
            .into_iter()
            .chain(chooser.list.iter().map(|country| picker::country_entry(country, chosen.contains(&country.tag.as_str()))))
            .collect();
        let config = country_picker_config(Id::new(("widget follow picker", placement.id.0)), c.picker_follow_list_max_height, false, pending && chooser.list.is_empty(), error.as_deref(), &[], false, true);
        let action = picker::picker(m, config, &entries);
        if let Some(action) = action.filter(|action| !retried(action, acts)) {
            let next = match action {
                picker::PickerAction::Choose(key) if key == NONE_KEY => OptionValue::NoCountry,
                action => apply_picker_action(action, false, &chosen, OptionValue::Country, OptionValue::Countries),
            };
            acts.push(set(Change::Option(follow.name.clone(), next)));
            expanded = false;
        }
    }
    ctx.data_mut(|data| data.insert_temp(expanded_key, expanded));
}

pub const FOLLOWED_COUNTRY: &str = "Followed Country";
pub const NO_COUNTRY_FOLLOWED: &str = "No Country Followed";
const NONE_KEY: &str = "__none__";

pub const NONE: &str = "None";

#[expect(clippy::too_many_arguments, reason = "multi-country picker draws mode tabs, chosen chips and inline country list")]
fn multi_countries(m: &mut Menu<'_>, placement: &Placement, entry: &ViewEntry, option: &OptionEntry, chooser: &CountryChooser<'_>, max_height: f32, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    use crate::components::picker::{self, ChosenCountry};
    let c = m.kit.c;
    let ctx = m.ctx();
    let mode_key = Id::new(("multi country mode", placement.id.0, option.name.as_str()));
    let grouped = placement.countries.group().is_some();
    let chosen: Vec<&str> = match placement.options.get(&option.name) {
        Some(OptionValue::Countries(tags)) => tags.iter().map(String::as_str).collect(),
        _ => Vec::new(),
    };
    let ranked = crate::catalogue::find(&placement.view).is_some_and(views::View::ranked);
    let opening = if grouped {
        MultiMode::Groups
    } else if chosen.is_empty() && ranked {
        MultiMode::Top
    } else {
        MultiMode::Choose
    };
    let mut mode = if grouped || m.scope.just_opened { opening } else { ctx.data(|data| data.get_temp::<MultiMode>(mode_key)).unwrap_or(opening) };
    if let Some(switched) = multi_mode_bar(m, placement, mode) {
        mode = switched;
        if switched == MultiMode::Top && !chosen.is_empty() {
            acts.push(set(Change::Option(option.name.clone(), OptionValue::Countries(Vec::new()))));
        }
        if switched != MultiMode::Groups && grouped {
            acts.push(set(Change::Countries(Countries::Follow)));
        }
    }
    ctx.data_mut(|data| data.insert_temp(mode_key, mode));
    match mode {
        MultiMode::Groups => return group_choice(m, placement, chooser, max_height, acts, set),
        MultiMode::Top => return top_countries(m, placement, entry, chooser, acts, set),
        MultiMode::Choose => {}
    }
    let adding_key = Id::new(("adding a country", placement.id.0, option.name.as_str()));
    if m.scope.just_opened {
        ctx.data_mut(|data| data.insert_temp(adding_key, false));
    }
    let adding = chosen.is_empty() || ctx.data(|data| data.get_temp::<bool>(adding_key)).unwrap_or(false);
    if !chosen.is_empty() {
        let chosen_rows: Vec<ChosenCountry<'_>> = chosen
            .iter()
            .map(|&tag| match chooser.list.iter().find(|country| country.tag == tag) {
                Some(country) => ChosenCountry { tag, name: country.display_name(), subtitle: None, art: country.art.as_ref(), present: true },
                None => ChosenCountry { tag, name: None, subtitle: Some(crate::chrome::NOT_AT_THIS_DATE), art: None, present: false },
            })
            .collect();
        if let Some(removed) = picker::chosen_list(m, Id::new(("chosen countries", placement.id.0, option.name.as_str())), &chosen_rows) {
            let next: Vec<String> = chosen.iter().filter(|&&tag| tag != removed).map(|&tag| tag.to_owned()).collect();
            acts.push(set(Change::Option(option.name.clone(), OptionValue::Countries(next))));
        }
        if !adding {
            let add = padded(m, |m| m.button_as(adding_key.with("button"), Kind::Quiet, Size::Small, None, ADD_COUNTRY, true));
            if add.clicked() {
                ctx.data_mut(|data| data.insert_temp(adding_key, true));
            }
            return;
        }
        m.separator();
    }
    let (pending, error) = picker::countries_status(&ctx);
    let entries: Vec<picker::PickerEntry<'_>> = chooser.list.iter().map(|country| picker::country_entry(country, chosen.contains(&country.tag.as_str()))).collect();
    let gone: Vec<String> = if chooser.list.is_empty() { Vec::new() } else { chosen.iter().filter(|&&tag| !chooser.list.iter().any(|country| country.tag == tag)).map(|tag| format!("{tag} isn’t in this recording at this date.")).collect() };
    let config = country_picker_config(Id::new(("widget country picker", placement.id.0, option.name.as_str())), max_height, true, pending && chooser.list.is_empty(), error.as_deref(), &gone, true, true);
    let action = picker::picker(m, config, &entries);
    if let Some(action) = action.filter(|action| !retried(action, acts)) {
        let next = apply_picker_action(action, true, &chosen, OptionValue::Country, OptionValue::Countries);
        acts.push(set(Change::Option(option.name.clone(), next)));
    }
    let _ = c;
}

fn group_rows(held: Option<&crate::groups::Held>, hour: i32) -> Vec<(Group, String)> {
    let mut rows = vec![(Group::Humans, crate::groups::HUMANS.to_owned())];
    if let Some(Ok(memberships)) = held {
        rows.extend(memberships.factions().map(|id| (Group::Faction(id.to_string()), memberships.faction_name(id, hour))));
    }
    rows.push((Group::War(String::new()), crate::groups::WAR.to_owned()));
    rows
}

fn grouped(ever: bool, group: Group) -> Countries {
    if ever { Countries::Ever(group) } else { Countries::Group(group) }
}

fn group_choice(m: &mut Menu<'_>, placement: &Placement, chooser: &CountryChooser<'_>, max_height: f32, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    use crate::components::picker;
    let c = m.kit.c;
    let held = chooser.rows.and_then(|rows| rows.groups.as_ref());
    let hour = chooser.rows.map_or(0, |rows| rows.hour);
    let current = placement.countries.group();
    let ever = matches!(placement.countries, Countries::Ever(_));
    if let Some(group) = current.filter(|group| !matches!(group, Group::Top(_))) {
        let id = Id::new(("group members", placement.id.0));
        let tabs = [(false, crate::groups::AT_HOUR, crate::groups::AT_HOUR_HINT), (true, crate::groups::EVER, crate::groups::EVER_HINT)];
        let labels: Vec<&str> = tabs.iter().map(|(_, label, _)| *label).collect();
        let tips: Vec<&str> = tabs.iter().map(|(_, _, tip)| *tip).collect();
        let picked = m.boxed(taffy::Style { padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), ..build::row(c.menu_row_gap) }, |m| {
            m.label(MEMBERS, c.group_font, c.group_ink, false);
            m.named(id, egui::accesskit::Role::Group, MEMBERS, |m| m.segments(id, &labels, &tips, Some(usize::from(ever)), false))
        });
        if let Some(at) = picked {
            let counts_ever = tabs[at].0;
            if counts_ever != ever {
                acts.push(set(Change::Countries(grouped(counts_ever, group.clone()))));
            }
        }
    }
    match held {
        Some(Err(why)) => padded(m, |m| m.note(why)),
        None => padded(m, |m| m.note(NOT_READ_YET)),
        Some(Ok(_)) => {}
    }
    let mut rows = Vec::new();
    for (group, label) in group_rows(held, hour) {
        let chosen = match (&group, current) {
            (Group::War(_), Some(Group::War(_))) => true,
            (_, Some(current)) => *current == group,
            (_, None) => false,
        };
        let response = m.item(&MenuItem::new(&label).checked(chosen));
        rows.push(response.id);
        if response.clicked() && !chosen {
            match group {
                Group::War(_) => {
                    if let Some(tag) = chooser.shown {
                        acts.push(set(Change::Countries(grouped(ever, Group::War(tag.to_owned())))));
                    }
                }
                group => acts.push(set(Change::Countries(grouped(ever, group)))),
            }
        }
    }
    kit_ui::menu_keys(&m.ctx(), &rows);
    let Some(Group::War(tag)) = current else { return };
    m.separator();
    let (pending, error) = picker::countries_status(&m.ctx());
    let entries: Vec<picker::PickerEntry<'_>> = chooser.list.iter().map(|country| picker::country_entry(country, country.tag == *tag)).collect();
    let config = country_picker_config(Id::new(("widget war picker", placement.id.0)), max_height, false, pending && chooser.list.is_empty(), error.as_deref(), &[], false, error.is_some());
    let action = picker::picker(m, config, &entries);
    if let Some(action) = action.filter(|action| !retried(action, acts))
        && let picker::PickerAction::Choose(chosen) = action
        && chosen != *tag
    {
        acts.push(set(Change::Countries(grouped(ever, Group::War(chosen)))));
    }
}

fn countries(m: &mut Menu<'_>, placement: &Placement, entry: &ViewEntry, chooser: &CountryChooser<'_>, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    use crate::components::picker::{self, ChosenCountry, PickerConfig, PickerEntry};
    let c = m.kit.c;
    let ctx = m.ctx();
    let options: Vec<&OptionEntry> = country_options(entry, placement).collect();
    if options.is_empty() {
        padded(m, |m| m.note(NO_COUNTRY_CHOICE));
        return;
    }
    let has_multi_countries = options.iter().any(|opt| opt.kind == OptionKind::Countries);
    let primary: Vec<&OptionEntry> = options.iter().copied().filter(|opt| !(has_multi_countries && opt.kind == OptionKind::Country && opt.name == views::common::FOLLOW.name)).collect();
    let per_height = if primary.len() > 1 { c.picker_split_list_max_height } else if has_multi_countries { c.picker_multi_list_max_height } else { c.picker_list_max_height };
    for (index, option) in primary.iter().enumerate() {
        if index > 0 {
            m.separator();
        }
        if primary.len() > 1 {
            m.caption(&option.label);
        }
        match option.kind {
            OptionKind::Countries => multi_countries(m, placement, entry, option, chooser, per_height, acts, set),
            OptionKind::Country => {
                let chosen: Vec<&str> = match placement.options.get(&option.name) {
                    Some(OptionValue::Country(Some(tag))) => vec![tag.as_str()],
                    _ => Vec::new(),
                };
                let unset = if option.name == app_state::layout::COUNTRY_OPTION { FOLLOW_HEADER } else { CLEAR_COUNTRY };
                let (pending, error) = picker::countries_status(&ctx);
                let mut entries = Vec::with_capacity(chooser.list.len() + 1);
                entries.push(picker::unset_entry(unset, Icon::Globe, chosen.is_empty()));
                for country in chooser.list {
                    entries.push(picker::country_entry(country, chosen.contains(&country.tag.as_str())));
                }
                let gone: Vec<String> = if chooser.list.is_empty() { Vec::new() } else { chosen.iter().filter(|&&tag| !chooser.list.iter().any(|country| country.tag == tag)).map(|tag| format!("{tag} isn’t in this recording at this date.")).collect() };
                let mut config = country_picker_config(Id::new(("widget country picker", placement.id.0, option.name.as_str())), per_height, false, pending && chooser.list.is_empty(), error.as_deref(), &gone, index == 0, error.is_some());
                config.search_placeholder = crate::header::FIND_A_COUNTRY;
                let action = picker::picker(m, config, &entries);
                if let Some(action) = action.filter(|action| !retried(action, acts)) {
                    let next = apply_picker_action(action, false, &chosen, OptionValue::Country, OptionValue::Countries);
                    acts.push(set(Change::Option(option.name.clone(), next)));
                    m.scope.close();
                }
            }
            OptionKind::Row { unset } | OptionKind::Rows { unset } => {
                let Some((spec, choices)) = crate::catalogue::choices(&placement.view, &option.name) else { continue };
                let multi = matches!(option.kind, OptionKind::Rows { .. });
                let chosen: Vec<&str> = match placement.options.get(&option.name) {
                    Some(OptionValue::Row(Some(key))) => vec![key.as_str()],
                    Some(OptionValue::Rows(keys)) => keys.iter().map(String::as_str).collect(),
                    _ => Vec::new(),
                };
                let follow = automatic(&placement.view, &option.name).map_or_else(|| unset_summary(app_state::layout::Unset::Follow, &option.label), str::to_owned);
                let unset_label = match (multi, unset) {
                    (true, _) => CLEAR_COUNTRIES,
                    (false, app_state::layout::Unset::Follow) => follow.as_str(),
                    (false, _) => CLEAR_COUNTRY,
                };
                let (listed_rows, row_error) = match chooser.listed(placement.id, &option.name) {
                    Some(Ok(listed)) => (listed.as_ref(), None),
                    Some(Err(why)) => (&[][..], Some(why.as_str())),
                    None => (&[][..], Some(NOT_READ_YET)),
                };
                if multi && !chosen.is_empty() {
                    let chips: Vec<ChosenCountry<'_>> = chosen
                        .iter()
                        .map(|&key| match listed_rows.iter().find(|row| row.key == key) {
                            Some(row) => ChosenCountry { tag: key, name: Some(row.label.as_str()), subtitle: row.group.as_deref(), art: row.art.as_ref().map(|art| &art.handle), present: true },
                            None => ChosenCountry { tag: key, name: None, subtitle: Some(NOT_AT_THIS_HOUR), art: None, present: false },
                        })
                        .collect();
                    if let Some(removed) = picker::chosen_list(m, Id::new(("chosen rows", placement.id.0, option.name.as_str())), &chips) {
                        let next: Vec<String> = chosen.iter().filter(|&&key| key != removed).map(|&key| key.to_owned()).collect();
                        acts.push(set(Change::Option(option.name.clone(), OptionValue::Rows(next))));
                    }
                    m.separator();
                }
                let labels: Vec<std::borrow::Cow<'_, str>> = listed_rows.iter().map(named).collect();
                let mut entries: Vec<PickerEntry<'_>> = Vec::with_capacity(listed_rows.len() + usize::from(!multi));
                if !multi {
                    entries.push(picker::unset_entry(unset_label, Icon::Globe, chosen.is_empty()));
                }
                for (row, label) in listed_rows.iter().zip(&labels) {
                    let selected = chosen.contains(&row.key.as_str());
                    if chooser.offered(placement.id, &option.name, row, selected) {
                        entries.push(row_entry(row, label.as_ref(), selected));
                    }
                }
                let gone: Vec<String> = if listed_rows.is_empty() { Vec::new() } else { chosen.iter().filter(|&&key| !listed_rows.iter().any(|row| row.key == key)).map(|key| format!("{}.", views::choices::absent(spec, &[key]))).collect() };
                let action = picker::picker(
                    m,
                    PickerConfig {
                        id: Id::new(("widget row picker", placement.id.0, option.name.as_str())),
                        search_label: choices.find,
                        search_placeholder: choices.find,
                        max_height: per_height,
                        multi,
                        loading: false,
                        error: row_error,
                        empty_message: NOTHING_TO_CHOOSE,
                        no_match: &|query| format!("{query} isn’t among the choices at this hour."),
                        gone: &gone,
                        autofocus_search: index == 0,
                        head: None,
                        retry: false,
                    },
                    &entries,
                );
                if let Some(action) = action.filter(|action| !retried(action, acts)) {
                    let next = apply_picker_action(action, multi, &chosen, OptionValue::Row, OptionValue::Rows);
                    acts.push(set(Change::Option(option.name.clone(), next)));
                    if !multi {
                        m.scope.close();
                    }
                }
            }
            _ => {}
        }
    }
}

pub const NOT_AT_THIS_HOUR: &str = "Not at this hour";
pub const LIVE: &str = "Live";
pub const FIXED: &str = "Fixed";
pub const WHOLE_CAMPAIGN: &str = "Whole Campaign";
pub const PIN_TO_A_DATE: &str = "Pin To A Date…";
pub const UP_TO_A_DATE: &str = "Up To A Date…";
pub const DATE_RANGE: &str = "Date Range…";
pub const PIN_TO_NOW: &str = "Pin To Now";

const TIME_MODES: &[(TimeKind, &str, &str)] = &[
    (TimeKind::Follow, LIVE, "Follow the Playback Clock"),
    (TimeKind::Campaign, WHOLE_CAMPAIGN, "Show the whole campaign as it stood at the end"),
    (TimeKind::Pin, PIN_TO_A_DATE, "Hold one moment while playback moves on"),
    (TimeKind::Range, DATE_RANGE, "Show a fixed stretch of the campaign"),
];

fn time_modes(supported: &[TimeKind]) -> impl Iterator<Item = (TimeKind, &'static str, &'static str)> + '_ {
    TIME_MODES.iter().copied().filter(|(kind, ..)| supported.contains(kind))
}

fn fixed_modes(supported: &[TimeKind], windowed: bool) -> impl Iterator<Item = (TimeKind, &'static str, &'static str)> + '_ {
    time_modes(supported).filter(move |(kind, ..)| !windowed || *kind != TimeKind::Follow).map(move |(kind, label, tooltip)| (kind, if windowed && kind == TimeKind::Pin { UP_TO_A_DATE } else { label }, tooltip))
}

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

fn time(m: &mut Menu<'_>, app: &App, placement: &Placement, entry: &ViewEntry, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    use crate::components::calendar::{CalendarBounds, DatePickerConfig, date_time_picker, validate_hour};

    let c = m.kit.c;
    let ctx = m.ctx();
    let read = app.read_by(placement.reads);
    let bounds = read.map(|(branch, _)| CalendarBounds::from_branch(branch));
    let sample_hour = read.and_then(|(_, now)| now);
    let refused_key = Id::new(("time popover refused", placement.id.0));
    let mut refused = if m.scope.just_opened { None } else { ctx.data(|data| data.get_temp::<String>(refused_key)) };

    let mut chosen_kind = None;
    let mut chosen_window = None;
    let current_kind = placement.time.kind();
    let has_campaign = bounds.is_some();
    let window = crate::catalogue::live_window(&placement.view, &placement.options);
    if window.is_none() {
        m.caption(popover_name(Popover::Time));
    }
    time_menu(m, current_kind, &entry.times, has_campaign, window, &mut chosen_kind, &mut chosen_window);

    if let Some(chosen) = chosen_window {
        refused = None;
        if window != Some(chosen) {
            acts.push(set(Change::Option(views::chart::WINDOW.name.to_owned(), OptionValue::Choice(chosen.to_owned()))));
        }
        if placement.time != TimeMode::Follow {
            acts.push(set(Change::Time(TimeMode::Follow)));
        }
        if window == Some(chosen) && placement.time == TimeMode::Follow {
            m.scope.close();
        }
    }

    if let Some(kind) = chosen_kind {
        refused = None;
        match kind {
            TimeKind::Follow => {
                if placement.time != TimeMode::Follow {
                    acts.push(set(Change::Time(TimeMode::Follow)));
                } else {
                    m.scope.close();
                }
            }
            TimeKind::Campaign => {
                if placement.time != TimeMode::Campaign {
                    acts.push(set(Change::Time(TimeMode::Campaign)));
                } else {
                    m.scope.close();
                }
            }
            TimeKind::Pin => {
                let held = match placement.time {
                    TimeMode::Range { to, .. } => bounds.as_ref().and_then(|b| validate_hour(b, to).ok()),
                    _ => None,
                };
                match (held, &bounds, sample_hour) {
                    (Some(valid), _, _) => acts.push(set(Change::Time(TimeMode::Pin(valid)))),
                    (None, Some(b), Some(hour)) => match validate_hour(b, hour) {
                        Ok(valid) => acts.push(set(Change::Time(TimeMode::Pin(valid)))),
                        Err(err) => refused = Some(format!("Can’t pin now: {}", err.message())),
                    },
                    _ => {}
                }
            }
            TimeKind::Range => {
                if let Some(b) = &bounds {
                    let next = carried_range(placement.time, b.first_recorded_hour().unwrap_or(b.first), b.last_recorded_hour().unwrap_or(b.last));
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
    if campaign_note.is_some() || refused.is_some() {
        padded(m, |m| {
            if let Some(note) = campaign_note {
                m.note(note);
            }
            if let Some(err) = &refused {
                m.wrapped(err, TypeRole::Label, c.negative_ink);
            }
        });
    }

    match placement.time {
        TimeMode::Pin(hour) => {
            let pin_text = match &bounds {
                Some(b) if b.contains(hour) => {
                    if b.gap_at(hour).is_some() {
                        format!("Pinned to {} · {}", widget_core::date::format_date_time(hour), crate::missing::RECORDING_GAP)
                    } else {
                        format!("Pinned to {}", widget_core::date::format_date_time(hour))
                    }
                }
                _ => dashboard_engine::PINNED_OUTSIDE.to_owned(),
            };
            m.separator();
            let pin = padded(m, |m| {
                m.wrapped(&pin_text, TypeRole::Label, c.overlay_ink);
                m.boxed(build::row(0.0), |m| m.button_as(Id::new(("pin to now", placement.id.0)), Kind::Secondary, Size::Small, None, PIN_TO_NOW, bounds.is_some() && sample_hour.is_some()))
            });
            if bounds.is_none() {
                kit_ui::on_hover_tooltip(pin.clone(), &m.kit, "Load this campaign to pin a new moment", false);
            }
            if pin.clicked()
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
        }
        TimeMode::Range { from, to } if entry.times.contains(&TimeKind::Range) => {
            if let Some(b) = &bounds {
                let kit = m.kit.clone();
                let (next_range, child_escape, child_hit) = m.slot(Id::new(("time range", placement.id.0)), |ui| {
                    let gap = kit.space(scene_style::SpaceRole::Md);
                    let field_w = f32::midpoint(ui.available_width() - gap, 0.0).floor().max(c.popover_min_inner_width);
                    let mut next_range = None;
                    let mut child_escape = false;
                    let mut child_hit = false;
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for (end, label, align) in [(false, "From", PopoverAlign::Start), (true, "To", PopoverAlign::End)] {
                            ui.allocate_ui_with_layout(Vec2::new(field_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                                let (value, other) = if end { (to, from) } else { (from, to) };
                                let out = date_time_picker(
                                    ui,
                                    &kit,
                                    DatePickerConfig {
                                        id: Id::new((if end { "time range to" } else { "time range from" }, placement.id.0)),
                                        label,
                                        hide_label: false,
                                        value: Some(value),
                                        other_value: Some(other),
                                        bounds: Some(b),
                                        commit_label: "Done",
                                        require_armed: false,
                                        muted_icon: false,
                                        width: field_w,
                                        align,
                                    },
                                    None,
                                );
                                child_escape |= out.consumed_escape;
                                child_hit |= out.pointer_inside_popup;
                                if let Some(hour) = out.changed {
                                    next_range = Some(if end { (hour.min(from), hour) } else { (hour, hour.max(to)) });
                                }
                            });
                        }
                    });
                    (next_range, child_escape, child_hit)
                });
                if child_hit {
                    m.scope.keep_open();
                }
                if child_escape {
                    m.scope.consume_escape();
                }
                if let Some((next_from, next_to)) = next_range
                    && (next_from != from || next_to != to)
                {
                    acts.push(set(Change::Time(TimeMode::Range { from: next_from, to: next_to })));
                }
                let spanned = b.gaps_in_range(from, to);
                if !spanned.is_empty() {
                    let list: Vec<String> = spanned.iter().map(|&(a, z)| widget_core::date::format_date_range(a, z)).collect();
                    let label = format!("{} · {}", crate::missing::RECORDING_GAP, list.join(", "));
                    padded(m, |m| m.note(&label));
                }
            }
        }
        _ => {}
    }

    match refused {
        Some(err) => ctx.data_mut(|data| {
            data.insert_temp(refused_key, err);
        }),
        None => ctx.data_mut(|data| data.remove::<String>(refused_key)),
    }
}

fn carried_range(time: TimeMode, first: i32, last: i32) -> TimeMode {
    match time {
        TimeMode::Range { from, to } => TimeMode::Range { from, to },
        TimeMode::Pin(hour) if (first..=last).contains(&hour) => TimeMode::Range { from: first, to: hour },
        _ => TimeMode::Range { from: first, to: last.max(first) },
    }
}

fn time_menu(m: &mut Menu<'_>, current: TimeKind, supported: &[TimeKind], has_campaign: bool, windowed: Option<&str>, chosen: &mut Option<TimeKind>, window: &mut Option<&'static str>) {
    let mut enabled_ids = Vec::new();
    let mut focus_target = None;
    if let Some(current_window) = windowed {
        m.caption(LIVE);
        for (key, label) in views::chart::WINDOWS {
            let selected = current == TimeKind::Follow && current_window == *key;
            let response = m.item(&MenuItem::new(label).checked(selected).reserve_icon_slot(false));
            enabled_ids.push(response.id);
            if focus_target.is_none() || selected {
                focus_target = Some(response.clone());
            }
            if response.clicked() {
                *window = Some(*key);
            }
        }
        m.caption(FIXED);
    }
    for (kind, label, tooltip) in fixed_modes(supported, windowed.is_some()) {
        let reason = time_mode_disabled_reason(kind, true, has_campaign);
        let selected = kind == current;
        let response = m.item(&MenuItem::new(label).checked(selected).disabled(reason.is_some()).reserve_icon_slot(false));
        if let Some(why) = reason {
            m.ctx().accesskit_node_builder(response.id, |node| node.set_description(why));
        }
        let response = kit_ui::on_hover_tooltip(response, &m.kit, reason.unwrap_or(tooltip), false);
        if reason.is_none() {
            enabled_ids.push(response.id);
            if focus_target.is_none() || selected {
                focus_target = Some(response.clone());
            }
        }
        if reason.is_none() && response.clicked() {
            *chosen = Some(kind);
        }
    }
    if let Some(target) = focus_target {
        m.scope.autofocus(&target);
    }
    kit_ui::menu_keys(&m.ctx(), &enabled_ids);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    use crate::arrange::SpotControls;

    #[test]
    fn a_number_option_saves_a_whole_number_in_its_range_and_empty_as_automatic() {
        let range = -1_000_000_000..=1_000_000_000;
        assert_eq!(number_entered(" -40 ", &range), Some(Some(-40)));
        assert_eq!(number_entered("", &range), Some(None), "an empty field fits the data");
        assert_eq!(number_entered("2000000000", &range), None, "outside the range nothing is saved");
        assert_eq!(number_entered("1.5", &range), None, "the old app took whole numbers");
        assert_eq!(number_entered("ten", &range), None);
    }

    #[test]
    fn the_settings_panel_holds_data_options_only_each_option_living_in_one_place() {
        use app_state::layout::ViewRef;
        let built = crate::catalogue::build();
        let held = |kind: &str| {
            let view = ViewRef { kind: kind.into(), view: "race".into() };
            let entry = built.view(&view).unwrap_or_else(|| panic!("{kind} race is catalogued"));
            entry.options.iter().filter(|option| in_settings(&view, option)).map(|option| option.name.as_str()).collect::<Vec<_>>()
        };
        assert_eq!(held("army-size"), ["countFor", "byType"], "the measure sits by the title; countries, Top and Always Show sit in the countries chip");
        assert_eq!(held("factories"), ["types", "split"]);
        assert_eq!(held("air-force-size"), ["ownership", "split"]);
        assert_eq!(held("territory"), ["rule"]);
        let ranked: Vec<TimeKind> = time_modes(&[TimeKind::Follow, TimeKind::Pin]).map(|(kind, ..)| kind).collect();
        assert_eq!(ranked, [TimeKind::Follow, TimeKind::Pin], "the time menu lists only the modes its view offers");
        assert_eq!(time_modes(&[TimeKind::Follow, TimeKind::Pin]).map(|(_, label, _)| label).collect::<Vec<_>>(), [LIVE, PIN_TO_A_DATE]);
    }

    #[test]
    fn switching_between_pin_and_date_range_keeps_the_shown_hour() {
        use app_state::layout::TimeMode;
        assert_eq!(super::carried_range(TimeMode::Pin(300), 10, 900), TimeMode::Range { from: 10, to: 300 }, "a pin becomes a range that ends at the pinned hour");
        assert_eq!(super::carried_range(TimeMode::Range { from: 40, to: 80 }, 10, 900), TimeMode::Range { from: 40, to: 80 }, "a range is kept");
        assert_eq!(super::carried_range(TimeMode::Follow, 10, 900), TimeMode::Range { from: 10, to: 900 }, "from Live, the whole recorded campaign, as the old app chose");
        assert_eq!(super::carried_range(TimeMode::Pin(5_000), 10, 900), TimeMode::Range { from: 10, to: 900 }, "a pin outside the recording does not carry");
    }

    pub(crate) fn kit_and_context() -> (crate::style::Styled, egui::Context) {
        let settings = app_state::settings::Settings::default();
        let styled = crate::style::styled(&crate::style::theme(&settings, scene_style::Mode::Dark).unwrap(), 1.0).unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.set_fonts(crate::style::fonts());
        ctx.set_global_style(crate::style::egui_style(&styled.tokens, &styled.styles, true));
        (styled, ctx)
    }

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    #[test]
    fn the_speed_popover_applies_a_custom_speed_only_inside_its_range() {
        let (styled, ctx) = kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 200.0));
        let id = Id::new("custom speed under test");
        let typed = |text: &mut String, events: Vec<egui::Event>, focus: bool| {
            let mut applied = None;
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                let anchor = AnchorRect::of(egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(10.0, 10.0)));
                crate::menu::popover(ui.ctx(), &kit, PopoverConfig::new(id.with("menu"), anchor, PLAYBACK_SPEED), |m| applied = custom_speed_row(m, id, text, focus));
            });
            out.textures_delta.clear();
            (applied, out)
        };
        let mut text = String::new();
        let (_, out) = typed(&mut text, Vec::new(), true);
        let update = out.platform_output.accesskit_update.expect("accesskit update");
        let labels: Vec<&str> = update.nodes.iter().filter_map(|(_, node)| node.label()).collect();
        assert!(labels.contains(&CUSTOM_SPEED_FIELD), "the field is named for a screen reader: {labels:?}");
        assert!(out.shapes.iter().count() > 0);
        for (wrong, why) in [("3000", "above the range"), ("0.1", "below the range"), ("fast", "not a number"), ("", "empty")] {
            text.clear();
            let (applied, _) = typed(&mut text, vec![egui::Event::Text(wrong.to_owned()), key(egui::Key::Enter)], false);
            assert_eq!(applied, None, "{wrong:?} is {why}, so Enter applies nothing");
            typed(&mut text, Vec::new(), true);
        }
        text.clear();
        let (applied, _) = typed(&mut text, vec![egui::Event::Text("2.5".to_owned()), key(egui::Key::Enter)], false);
        assert_eq!(applied, Some(Speed::custom(2.5).unwrap()), "Enter applies a speed inside the range: {text:?}");
        assert_eq!(custom_text(Speed::custom(2.5).unwrap()), "2.5", "the field opens on the speed in use");
        assert_eq!(app_state::playback::custom_range(), "Between 0.25 and 1440 game hours per second");
    }

    #[test]
    fn each_widget_popover_anchors_to_its_own_header_control_rect() {
        let menu = egui::Rect::from_min_size(egui::pos2(460.0, 105.0), Vec2::splat(28.0));
        let time = egui::Rect::from_min_size(egui::pos2(380.0, 107.0), Vec2::new(72.0, 24.0));
        let view = egui::Rect::from_min_size(egui::pos2(300.0, 107.0), Vec2::new(72.0, 24.0));
        let country = egui::Rect::from_min_size(egui::pos2(200.0, 107.0), Vec2::new(92.0, 24.0));
        let measure = egui::Rect::from_min_size(egui::pos2(150.0, 107.0), Vec2::new(60.0, 24.0));
        let spot = Spot {
            placement: PlacementId(1),
            title: "Factories".to_owned(),
            rect: egui::Rect::from_min_size(egui::pos2(100.0, 100.0), Vec2::new(400.0, 300.0)),
            controls: SpotControls {
                grip: None,
                menu: Some(menu),
                country: Some(country),
                time: Some(time),
                view_menu: Some(view),
                measure: Some(measure),
                icon: None,
                country_label: None,
                time_label: None,
                view_label: None,
                measure_label: None,
            },
            table: None,
        };
        let styles = scene_style::FamilyStyles::at(scene_style::Scale::ONE);
        let c = &styles.chrome;
        assert_eq!(control_anchor(c, &spot, Popover::Settings, 38.0).rect, menu);
        assert_eq!(control_anchor(c, &spot, Popover::Time, 38.0).rect, time);
        assert_eq!(control_anchor(c, &spot, Popover::View, 38.0).rect, view);
        assert_eq!(control_anchor(c, &spot, Popover::Countries, 38.0).rect, country);
        assert_eq!(control_anchor(c, &spot, Popover::Measure, 38.0).rect, measure);

        let view = app_state::layout::ViewRef { kind: "factories".into(), view: "race".into() };
        let placement = crate::catalogue::build().placement(&view, PlacementId(1), None).expect("the factories race is catalogued");
        assert!(super::folded(&spot, &placement).is_empty(), "with every chip in the header the gear offers none of them");
        let narrow = Spot { controls: SpotControls { measure: None, view_menu: None, ..spot.controls.clone() }, ..spot.clone() };
        assert_eq!(super::folded(&narrow, &placement), [Popover::Measure, Popover::View], "a chip the header folded away is offered in the gear, measure first");
        assert_eq!(control_anchor(c, &narrow, Popover::Measure, 38.0).rect, menu, "and its menu opens from the gear");
        let unseen = Spot { controls: SpotControls::default(), ..spot };
        assert!(super::folded(&unseen, &placement).is_empty(), "a header not drawn yet folds nothing");
    }

    #[test]
    fn the_widget_icon_menu_offers_only_what_it_can_do_and_no_disabled_custom_icon_entries() {
        let labels = |can_remove| super::icon_menu_entries(can_remove).into_iter().map(|(_, item)| (item.label, item.disabled)).collect::<Vec<_>>();
        assert_eq!(labels(false), [(crate::shell::WIDGET_SETTINGS, false)]);
        assert_eq!(labels(true), [(crate::shell::WIDGET_SETTINGS, false), (REMOVE, false)], "Remove only while editing the page");
    }
}

fn campaign_field(m: &mut Menu<'_>, app: &App, placement: &Placement, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    let c = m.kit.c;
    let id = placement.id;
    let label = campaign_label(app, placement.reads);
    let menu_id = Id::new(("campaign menu", id.0));
    let button = setting_row(m, CAMPAIGN, |m| m.button_as(menu_id.with("button"), Kind::Secondary, Size::Small, None, &label, true));
    let named = campaign_control(&label);
    button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &named));
    let ctx = m.ctx();
    if button.clicked() {
        kit_ui::popover_toggle(&ctx, menu_id, Some(button.id));
    }
    if !kit_ui::popover_is_open(&ctx, menu_id) {
        return;
    }
    let config = PopoverConfig::new(menu_id, AnchorRect::of(button.rect), CHOOSE_CAMPAIGN).align(PopoverAlign::Start).min_width(c.widget_menu_min_width).max_height(c.sub_popover_max_height).padding(Vec2::splat(c.widget_menu_pad)).opener(Some(button.id));
    sub_popover(m, config, |s| {
        let name = |recording: &app_state::session::Recording| app.notes().value().name(recording).to_owned();
        let hint = app.campaigns().shown().map_or_else(|| CURRENT_CAMPAIGN.to_owned(), |(recording, _)| format!("Now {}", name(recording)));
        let shown = placement.reads == Reads::Shown;
        if s.item(&MenuItem::new(DEFAULT_CAMPAIGN).icon(Icon::Star).hint(&hint).checked(shown)).clicked() {
            if !shown {
                acts.push(set(Change::Reads(Reads::Shown)));
            }
            s.scope.close();
        }
        let open: Vec<(app_state::session::Role, String)> = app
            .campaigns()
            .roles()
            .filter_map(|(role, slot)| match slot.state() {
                Campaign::Open { recording, .. } => Some((role, name(recording))),
                _ => None,
            })
            .collect();
        if !open.is_empty() {
            s.caption(OPEN_CAMPAIGNS);
        }
        for (role, title) in &open {
            let on = placement.reads == Reads::Role(*role);
            if s.item(&MenuItem::new(title).icon(Icon::Flag).checked(on)).clicked() {
                if !on {
                    acts.push(set(Change::Reads(Reads::Role(*role))));
                }
                s.scope.close();
            }
        }
        for (_, slot) in app.campaigns().roles().filter(|(_, slot)| matches!(slot.state(), Campaign::Opening { .. })) {
            let stem = slot.path().and_then(|path| path.file_stem()).map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
            padded(s, |s| s.note(&format!("Loading {stem}…")));
        }
        let entries = app.library().entries();
        let reading = matches!(app.library().state(), app_state::library::Listing::Reading { .. });
        if reading && entries.is_empty() {
            padded(s, |s| s.note(READING_FOLDER));
        }
        if entries.is_empty() {
            return;
        }
        s.caption(OPEN_ANOTHER);
        let query_id = Id::new(("campaign query", id.0));
        let ctx = s.ctx();
        let mut query: String = ctx.data(|data| data.get_temp(query_id)).unwrap_or_default();
        if entries.len() > c.campaign_search_from_count as usize {
            padded(s, |s| s.field(query_id.with("field"), &mut query, FIND_RECORDING, FIND_RECORDING, Some(Icon::Search)));
            ctx.data_mut(|data| data.insert_temp(query_id, query.clone()));
        }
        let words = query.trim().to_lowercase();
        let folder = |entry: &app_state::library::Entry| entry.path.parent().and_then(|parent| parent.file_name()).map(|name| name.to_string_lossy().to_lowercase()).unwrap_or_default();
        let library: Vec<&app_state::library::Entry> = entries.iter().filter(|entry| app.campaigns().holding(&entry.path).is_none()).filter(|entry| words.is_empty() || entry.name.to_lowercase().contains(&words) || folder(entry).contains(&words)).collect();
        s.scroll(query_id.with("scroll"), c.sub_popover_scroll_height, |s| {
            for entry in &library {
                if s.item(&MenuItem::new(&entry.name).icon(Icon::Folder)).clicked() {
                    acts.push(Act::app(AppEvent::Assign(id, entry.path.clone())));
                    s.scope.close();
                }
            }
            if library.is_empty() && !reading {
                padded(s, |s| s.note(if words.is_empty() { ALL_OPEN } else { NO_MATCHING_RECORDINGS }));
            }
        });
    });
}

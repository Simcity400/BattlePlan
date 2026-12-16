use app_state::app::{App, AppEvent};
use app_state::frame::{Frames, FramesEvent, Popover};
use app_state::layout::{Change, Countries, Group, OptionEntry, OptionKind, OptionValue, PageId, Placement, PlacementId, Reads, TimeKind, TimeMode, ViewEntry, ViewRef};
use app_state::session::{Campaign, Slot};
use app_state::pages::{PageTask, PagesEvent, Panel, Shift};
use app_state::playback::{PlaybackEvent, Speed};
use egui::{Id, Vec2};
use scene_style::TypeRole;

use crate::arrange::{
    ADD_AS_WIDGET, CANCEL, CHOICES, CLEAR_COUNTRIES, CLEAR_COUNTRY, CLOSE, CONFIRM_DELETE, CONFIRM_DISCARD, CONFIRM_RESET, CountryChooser,
    DELETE_PAGE, FOLLOW_HEADER, NAME, NOT_READ_YET, NOTHING_TO_CHOOSE, REMOVE, RENAME, RESET_PAGES, RESET_WIDGET, SAVE, Spot,
    TITLE, UNDO, ZOOM, editing, own_views,
};
use crate::components::{
    self as kit_ui, AnchorRect, Availability, ConfirmChoice, Confirmation, Kind, Kit, MenuItem, PopoverAlign, PopoverConfig, PopoverHeadingActions, Size,
};
use crate::chrome::Act;
use crate::icons::Icon;
use crate::menu::build::{Height, Segments, Steps};
use crate::menu::{Menu, build};

pub const NO_COUNTRY_CHOICE: &str = "This view has no country choice.";
pub const CAMPAIGN: &str = "Campaign";
pub const THIS_CAMPAIGN: &str = "This Campaign";
pub const CURRENT_CAMPAIGN: &str = "Current Campaign";
pub const OPEN_CAMPAIGNS: &str = "Open";
pub const OPEN_ANOTHER: &str = "Open Another Recording";
pub const FIND_RECORDING: &str = "Find A Recording";
pub const NO_MATCHING_RECORDINGS: &str = "No matching recordings.";
pub const ALL_OPEN: &str = "Every recording in your folder is already open.";
pub const READING_FOLDER: &str = "Reading your recordings folder…";
pub const CHOOSE_CAMPAIGN: &str = "Choose the Widget’s Campaign";
pub const NOT_LOADED: &str = "(not loaded)";
pub const RENAME_PAGE: &str = "Rename Page";

pub fn campaign_label(app: &App, reads: Reads) -> String {
    match reads {
        Reads::Shown => THIS_CAMPAIGN.to_owned(),
        Reads::Role(role) => match app.campaigns().slot(role).map(Slot::state) {
            Some(Campaign::Open { recording, .. }) => app.notes().value().name(recording).to_owned(),
            _ => format!("Campaign {} {NOT_LOADED}", role.0),
        },
    }
}

pub fn campaign_control(label: &str) -> String {
    format!("Widget campaign: {label}")
}

pub use app_base::ui_types::IconMenu;

fn pages(event: PagesEvent) -> Act {
    Act::app(AppEvent::Pages(event))
}

fn frames(event: FramesEvent) -> Act {
    Act::app(AppEvent::Frames(event))
}

pub fn popover_name(popover: Popover) -> &'static str {
    match popover {
        Popover::Settings => crate::shell::WIDGET_SETTINGS,
        Popover::Countries => "Countries",
        Popover::Time => "Time",
        Popover::View => "View",
        Popover::Measure => views::MEASURE,
    }
}

pub use crate::components::{drafted, keep};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PageAction {
    Rename,
    MoveUp,
    MoveDown,
    Delete,
    Reset,
    Icon(crate::icon_style::Choice),
}

pub fn page_actions(ctx: &egui::Context, kit: &Kit, app: &App, page: &PageId, id: Id, anchor: AnchorRect, acts: &mut Vec<Act>) {
    let document = app.pages().document();
    let Some(index) = document.pages.iter().position(|each| each.id == *page) else {
        kit_ui::popover_close(ctx, id, false);
        return;
    };
    let label = app.pages().label(&document.pages[index]).to_owned();
    let delete_title = format!("Delete “{label}”?");
    let target = crate::icon_style::Target::Sidebar(crate::icon_style::page(page));
    let mut entries = page_menu(index, document.pages.len(), &delete_title, !app.pages().at_defaults());
    let at = entries.iter().position(|(action, _)| *action == PageAction::Delete).unwrap_or(entries.len());
    let icons = crate::icon_style::entries(app.settings().value(), &target).into_iter().map(|(choice, item)| (PageAction::Icon(choice), item));
    entries.splice(at..at, icons);
    let actions: Vec<PageAction> = entries.iter().map(|(action, _)| *action).collect();
    let items: Vec<MenuItem<'_>> = entries.into_iter().map(|(_, item)| item).collect();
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
            PageAction::Icon(choice) => crate::icon_style::choose(ctx, app.settings().value(), (target, &label), anchor.rect, choice, acts),
        }
    }
    if out.closed {
        kit_ui::popover_close(ctx, id, false);
    }
}

pub const KEEP_ONE_PAGE: &str = "Keep at least one page";

fn page_menu(index: usize, count: usize, delete_title: &str, can_reset: bool) -> Vec<(PageAction, MenuItem<'_>)> {
    let only_page = count <= 1;
    let delete = MenuItem::new(DELETE_PAGE).icon(Icon::Trash).danger(true).disabled(only_page).confirm(Confirmation { title: delete_title, action: CONFIRM_DELETE });
    let mut entries = vec![
        (PageAction::Rename, MenuItem::new(RENAME).icon(Icon::Edit).key(Some(app_state::keys::RENAME_KEY))),
        (PageAction::MoveUp, MenuItem::new("Move Page Up").icon(Icon::ChevronUp).disabled(index == 0)),
        (PageAction::MoveDown, MenuItem::new("Move Page Down").icon(Icon::ChevronDown).disabled(index + 1 >= count)),
        (PageAction::Delete, if only_page { delete.hint(KEEP_ONE_PAGE) } else { delete }),
    ];
    if can_reset {
        let reset = MenuItem::new(RESET_PAGES).icon(Icon::Refresh).danger(true).confirm(Confirmation { title: "Reset All Pages?", action: "Reset All Pages" });
        entries.push((PageAction::Reset, reset));
    }
    entries
}

pub const CANT_PIN_NOW: &str = "Can’t Pin Now";
pub const GROUPS_UNAVAILABLE: &str = "Groups Unavailable";

pub(crate) fn speed_popover(ctx: &egui::Context, kit: &Kit, current: Speed, title: &str, id: Id, anchor: AnchorRect, align: PopoverAlign, acts: &mut Vec<Act>) {
    let kit = kit.compact();
    let c = &kit.c;
    let config = PopoverConfig::new(id, anchor, title).align(align).width(c.speed_menu_width).padding(Vec2::splat(c.widget_menu_pad)).opener(kit_ui::popover_opener(ctx, id));
    let speeds: Vec<(Speed, String)> = Speed::all().map(|speed| (speed, speed.label())).collect();
    let out = crate::menu::popover(ctx, &kit, config, |m| {
        m.boxed(taffy::Style { padding: crate::menu::build::pad(m.kit.menu.pad_x, m.kit.menu.pad_y), ..crate::menu::build::row(0.0) }, |m| m.group(title));
        let mut rows = Vec::new();
        let mut chosen = None;
        for (speed, label) in &speeds {
            let selected = *speed == current;
            let response = m.item_as(id.with(("speed", label.as_str())), &MenuItem::new(label).checked(selected).reserve_icon_slot(false));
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
        let field_id = id.with("custom");
        let held = field_id.with("text");
        let mut text = if m.scope.just_opened { custom_text(current) } else { m.ctx().data(|data| data.get_temp::<String>(held)).unwrap_or_else(|| custom_text(current)) };
        let (field, applied) = custom_speed_field(m, field_id, &mut text, current);
        rows.push(field.id);
        m.ctx().data_mut(|data| data.insert_temp(held, text));
        match applied {
            Some(Typed::Apply(speed)) => {
                if speed != current {
                    acts.push(Act::app(AppEvent::Playback(PlaybackEvent::Speed(speed))));
                }
                m.scope.close();
            }
            Some(Typed::Escape) => m.scope.close(),
            None => {}
        }
        match chosen {
            Some(row) => m.scope.autofocus(&row),
            None => m.scope.autofocus(&field),
        }
        kit_ui::menu_keys(&m.ctx(), &rows);
    });
    if out.closed {
        kit_ui::popover_close(ctx, id, false);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Typed {
    Apply(Speed),
    Escape,
}

fn custom_speed_field(m: &mut crate::menu::Menu<'_>, id: Id, text: &mut String, current: Speed) -> (egui::Response, Option<Typed>) {
    let applied = !current.is_preset();
    let c = m.kit.c;
    let typed = text.trim().to_owned();
    let refusal = (!typed.is_empty()).then(|| Speed::custom(typed.parse::<f64>().unwrap_or(f64::NAN)).err()).flatten();
    let ground = applied.then_some(c.row_selected_band);
    let style = taffy::Style { padding: crate::menu::build::pad(m.kit.menu.pad_x, m.kit.menu.pad_y), ..crate::menu::build::row(m.kit.menu.gap) };
    let at = match ground {
        Some(role) => m.add(style, crate::menu::Kind::Fill { role, radius: m.kit.tokens.radius.get(c.chip_radius), opacity: 1.0 }),
        None => m.add(style, crate::menu::Kind::Box),
    };
    let field = m.inside(at, |m| {
        let field = m.field_with(id, text, CUSTOM_SPEED_FIELD, CUSTOM, build::FieldExtras { icon: None, unit: Some(SPEED_UNIT), refused: refusal.is_some() });
        if applied {
            m.check(true);
        }
        field
    });
    let (enter, escape) = m.ctx().input(|input| (input.key_pressed(egui::Key::Enter), input.key_pressed(egui::Key::Escape)));
    let typed = if escape && (field.has_focus() || field.lost_focus()) {
        Some(Typed::Escape)
    } else if enter && field.lost_focus() {
        custom_speed(text, current).map(Typed::Apply)
    } else {
        None
    };
    let field = match &refusal {
        Some(why) => {
            m.ctx().accesskit_node_builder(field.id, |node| node.set_description(why.as_str()));
            kit_ui::on_hover_tooltip(field, &m.kit, why, false)
        }
        None => field,
    };
    (field, typed)
}

pub const SPEED_UNIT: &str = "h/s";
pub const CUSTOM: &str = "Custom";
pub const CUSTOM_SPEED_FIELD: &str = "Custom speed in game hours per second";

fn custom_text(current: Speed) -> String {
    if current.is_preset() { String::new() } else { current.hours_figure() }
}

fn custom_speed(text: &str, current: Speed) -> Option<Speed> {
    if !current.is_preset() && text.trim() == current.hours_figure() {
        return Some(current);
    }
    text.trim().parse::<f64>().ok().and_then(|hours| Speed::custom(hours).ok())
}

pub fn panel_overlays(ctx: &egui::Context, kit: &Kit, app: &App, panel: &Panel, offer: &crate::add_widgets::Offer<'_>, acts: &mut Vec<Act>) {
    match panel {
        Panel::Closed => {}
        Panel::Picker { query, chosen } => crate::add_widgets::modal(ctx, kit, app, query, chosen.as_ref(), offer, acts),
        Panel::ConfirmDiscard => confirm_menu(ctx, kit, crate::frame::Ctl::Discard, Confirmation { title: "Discard Changes?", action: CONFIRM_DISCARD }, acts),
        Panel::ConfirmReset => confirm_menu(ctx, kit, crate::frame::Ctl::ResetLayout, Confirmation { title: "Reset This Layout?", action: CONFIRM_RESET }, acts),
    }
}

pub fn page_task_overlay(ctx: &egui::Context, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    match app.pages().task() {
        PageTask::Idle => {}
        PageTask::Renaming { .. } if ctx.read_response(crate::frame::input::page_name_id()).is_some() => {}
        PageTask::Renaming { label, .. } => rename_page_modal(ctx, kit, label, acts),
        PageTask::Deleting { page } => {
            let label = app.pages().document().page(page).map(|page| app.pages().label(page).to_owned()).unwrap_or_default();
            let at = app.pages().document().pages.iter().position(|shown| shown.id == *page).unwrap_or(0);
            let title = format!("Delete “{label}”?");
            confirm_menu(ctx, kit, crate::frame::Ctl::Page(at), Confirmation { title: &title, action: CONFIRM_DELETE }, acts);
        }
    }
}

pub fn frame_overlay(ctx: &egui::Context, kit: &Kit, app: &App, spots: &[Spot], chooser: &CountryChooser<'_>, icon_menu: Option<&IconMenu>, acts: &mut Vec<Act>) {
    match app.frames() {
        Frames::Resting { .. } => {}
        Frames::Open { placement, popover, .. } => {
            if let (Some(spot), Some(chosen)) = (spots.iter().find(|spot| spot.placement == *placement), app.pages().placement(*placement)) {
                widget_popover(ctx, kit, app, spot, chosen, *popover, chooser, acts);
            }
        }
        Frames::Undoable { placement, left, .. } => {
            undo_toast(ctx, kit, spots, *placement, *left, acts);
        }
    }
    if let Some(menu) = icon_menu {
        icon_context_menu(ctx, kit, app, menu, acts);
    }
}

fn undo_toast(ctx: &egui::Context, kit: &Kit, spots: &[Spot], placement: PlacementId, left: f64, acts: &mut Vec<Act>) {
    let title = spots.iter().find(|spot| spot.placement == placement).map(|spot| spot.title.clone()).unwrap_or_default();
    let text = format!("{title} {}", crate::arrange::RESET);
    let countdown = crate::menu::toast::Countdown { left, total: app_state::frame::UNDO_SECONDS };
    let shown = crate::menu::toast::Toast { id: Id::new("undo toast"), icon: Icon::Undo, tone: kit.c.overlay_quiet_ink, text: &text, action: Some(UNDO), countdown: Some(countdown), lasts: false };
    if crate::menu::toast::toast(ctx, kit, &shown) == crate::menu::toast::Outcome::Action {
        acts.push(frames(FramesEvent::Undo));
    }
}

fn rename_page_modal(ctx: &egui::Context, kit: &Kit, label: &str, acts: &mut Vec<Act>) {
    let id = Id::new("rename page");
    let field_id = Id::new("page name");
    let out = crate::menu::modal::dialog(ctx, kit, id, RENAME_PAGE, |m| {
        let mut text = label.to_owned();
        let response = m.field(field_id, &mut text, NAME, "", None);
        if m.scope.just_opened || (!response.has_focus() && !response.lost_focus() && m.ctx().memory(|memory| memory.focused().is_none())) {
            response.request_focus();
        }
        if response.changed() {
            acts.push(pages(PagesEvent::Name(text)));
        }
        let (enter, escaped) = m.ctx().input(|input| (input.key_pressed(egui::Key::Enter), input.key_pressed(egui::Key::Escape)));
        let entered = enter && response.lost_focus();
        m.buttons(|m| {
            if m.button(Kind::Secondary, Size::Regular, CANCEL).clicked() {
                acts.push(pages(PagesEvent::Back));
            }
            if m.button(Kind::Primary, Size::Regular, SAVE).clicked() || entered {
                acts.push(pages(PagesEvent::Confirm));
            }
        });
        escaped
    });
    if out.dismissed || out.inner {
        acts.push(pages(PagesEvent::Back));
    }
}

fn confirm_menu(ctx: &egui::Context, kit: &Kit, asked: crate::frame::Ctl, confirmation: Confirmation<'_>, acts: &mut Vec<Act>) {
    let id = Id::new(("confirm", confirmation.action));
    let opener = crate::frame::input::id_of(asked);
    let anchor = ctx.read_response(opener).map_or_else(|| egui::Rect::from_center_size(ctx.content_rect().center_top(), Vec2::ZERO), |response| response.rect);
    let config = PopoverConfig::new(id, AnchorRect::of(anchor), confirmation.title).align(PopoverAlign::End).padding(Vec2::splat(kit.c.widget_menu_pad)).opener(Some(opener));
    let out = crate::menu::popover(ctx, kit, config, |m| {
        let entered = m.scope.just_opened;
        m.confirm(confirmation, entered)
    });
    match out.inner {
        ConfirmChoice::Confirm => acts.push(pages(PagesEvent::Confirm)),
        ConfirmChoice::Cancel => acts.push(pages(PagesEvent::Back)),
        ConfirmChoice::Pending if out.closed => acts.push(pages(PagesEvent::Back)),
        ConfirmChoice::Pending => {}
    }
}

fn control_anchor(c: &scene_style::ChromeStyle, spot: &Spot, popover: Popover, bar: f32) -> AnchorRect {
    let action = chrome_controls::metrics::icon_button(c, chrome_controls::Density::Regular).hit;
    let fallback = egui::Rect::from_min_size(egui::pos2(spot.rect.right() - action - c.popover_gap, spot.rect.top() + f32::midpoint(bar - action, 0.0)), Vec2::splat(action));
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
    let has_rows = shown.is_some_and(|entry| country_options(entry, placement).any(|option| matches!(option.kind, OptionKind::Row { .. } | OptionKind::Rows { .. })));
    let label_kind = if popover == Popover::Countries && has_rows { CHOICES } else { popover_name(popover) };
    let accessible_label = format!("{} · {label_kind}", spot.title);
    let anchor = control_anchor(c, spot, popover, kit.bar);
    let pop_id = Id::new(("widget popover", id.0, popover as u8));
    let base = PopoverConfig::new(pop_id, anchor, &accessible_label).align(PopoverAlign::End).padding(Vec2::splat(c.widget_menu_pad));
    let config = match popover {
        Popover::Settings => base.min_width(c.widget_settings_width).expand_in_place(),
        Popover::View => base.min_width(c.widget_menu_min_width),
        Popover::Countries => base.width(c.widget_countries_width),
        Popover::Time => match (placement.time, shown) {
            (TimeMode::Range { .. }, Some(entry)) if entry.times_for(&placement.options).contains(&TimeKind::Range) => base.width(c.time_popover_width),
            _ => base.min_width(c.widget_menu_min_width),
        },
        Popover::Measure if crate::catalogue::measure(&placement.view).is_none() && crate::catalogue::header_rows(&placement.view).is_some() => base.align(PopoverAlign::Start).width(c.widget_countries_width),
        Popover::Measure => base.align(PopoverAlign::Start).min_width(c.widget_menu_min_width),
    };
    let out = crate::menu::popover(ctx, kit, config, |m| {
        let Some(entry) = shown else {
            let head = m.heading(popover_name(popover), PopoverHeadingActions { delete: editing(app).is_some().then_some(REMOVE), close: CLOSE, ..Default::default() });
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
            Popover::Settings => settings(m, app, placement, entry, chooser, spot.table.as_ref(), (spot.drilled.as_ref(), &spot.held, spot.sibling.as_ref()), (&folded(spot, placement, entry), spot.controls.measure_label.as_deref(), folded_expand(spot, app.expanded(), editing(app).is_some()).map(|expand| (expand, expand_key(app.keymap(), expand))), spot.drawn_view.as_ref()), acts, &set),
            Popover::View => view_menu(m, placement, spot.drawn_view.as_ref(), acts, &set),
            Popover::Countries => countries(m, app.pages().catalogue(), placement, entry, chooser, spot.drawn_view.as_ref(), acts, &set),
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
    Style(crate::icon_style::Choice),
    Remove,
}

fn icon_menu_entries(can_remove: bool, styles: Vec<(crate::icon_style::Choice, MenuItem<'static>)>) -> Vec<(IconAction, MenuItem<'static>)> {
    let mut entries = vec![(IconAction::Settings, MenuItem::new(crate::shell::WIDGET_SETTINGS).icon(Icon::Sliders))];
    entries.extend(styles.into_iter().map(|(choice, item)| (IconAction::Style(choice), item)));
    if can_remove {
        entries.push((IconAction::Remove, MenuItem::new(REMOVE).icon(Icon::Trash).danger(true)));
    }
    entries
}

fn icon_context_menu(ctx: &egui::Context, kit: &Kit, app: &App, menu: &IconMenu, acts: &mut Vec<Act>) {
    let can_remove = editing(app).is_some();
    let target = crate::icon_style::Target::Widget(menu.view.kind.clone());
    let (actions, items): (Vec<IconAction>, Vec<MenuItem<'_>>) = icon_menu_entries(can_remove, crate::icon_style::entries(app.settings().value(), &target)).into_iter().unzip();
    let out = kit_ui::context_menu(ctx, kit, Id::new(("widget icon menu", menu.placement.0)), AnchorRect::at(menu.anchor), &format!("{} icon", menu.title), &items);
    if let Some(action) = out.chosen.and_then(|at| actions.get(at).copied()) {
        match action {
            IconAction::Settings => acts.push(frames(FramesEvent::Open(menu.placement, Popover::Settings))),
            IconAction::Style(choice) => crate::icon_style::choose(ctx, app.settings().value(), (target, &menu.title), egui::Rect::from_min_size(menu.anchor, egui::Vec2::ZERO), choice, acts),
            IconAction::Remove if can_remove => acts.push(pages(PagesEvent::Remove(menu.placement))),
            IconAction::Remove => {}
        }
    }
    if out.closed {
        acts.push(Act::CloseIconMenu);
    }
}

pub fn header_tooltips(ctx: &egui::Context, kit: &Kit, app: &App, spots: &[Spot], chooser: &CountryChooser<'_>, pointer: Option<egui::Pos2>) {
    if let Some(pointer) = pointer.or_else(|| ctx.pointer_hover_pos())
        && pointed_tooltip(ctx, kit, app, spots, chooser, pointer)
    {
        return;
    }
    let Some(spot) = keyed_reading(ctx, kit.c.toast_ms, app.input().focus()).and_then(|placement| spots.iter().find(|spot| spot.placement == placement)) else { return };
    if let Some(chip) = spot.controls.time.or(spot.controls.menu.filter(|_| timed(app, spot))) {
        kit_ui::header_reading(ctx, kit, Id::new(("header tip", spot.placement.0, "time")), &time_reading(kit, app, spot, chooser), chip);
    }
}

#[derive(Clone, Copy)]
struct Arrival {
    placement: PlacementId,
    at: f64,
    frame: u64,
    landed: bool,
}

fn arrival_key() -> Id {
    Id::new("keys arrived at widget")
}

pub(crate) fn keys_arrived(ctx: &egui::Context, into: app_state::input::Surface) {
    let app_state::input::Surface::Widget(placement) = into else { return };
    let (at, frame) = (ctx.input(|input| input.time), ctx.cumulative_frame_nr());
    ctx.data_mut(|data| data.insert_temp(arrival_key(), Arrival { placement, at, frame, landed: false }));
}

fn keyed_reading(ctx: &egui::Context, toast_ms: u32, focus: app_state::input::Surface) -> Option<PlacementId> {
    let mut arrival = ctx.data(|data| data.get_temp::<Arrival>(arrival_key()))?;
    let (now, frame) = (ctx.input(|input| input.time), ctx.cumulative_frame_nr());
    let moved = ctx.input(|input| input.pointer.delta() != Vec2::ZERO || input.events.iter().any(|event| matches!(event, egui::Event::PointerMoved(_))));
    let focused = focus == app_state::input::Surface::Widget(arrival.placement);
    let left = std::time::Duration::from_millis(u64::from(toast_ms)).as_secs_f64() - (now - arrival.at);
    let interrupted = arrival.frame.saturating_add(1) < frame;
    if moved || left <= 0.0 || interrupted || (arrival.landed && !focused) || !kit_ui::keyboard_led(ctx) {
        ctx.data_mut(|data| data.remove::<Arrival>(arrival_key()));
        return None;
    }
    arrival.landed |= focused;
    arrival.frame = frame;
    ctx.data_mut(|data| data.insert_temp(arrival_key(), arrival));
    ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
    focused.then_some(arrival.placement)
}

fn pointed_tooltip(ctx: &egui::Context, kit: &Kit, app: &App, spots: &[Spot], chooser: &CountryChooser<'_>, pointer: egui::Pos2) -> bool {
    for spot in spots {
        if let Some(rect) = spot.controls.time.filter(|rect| rect.contains(pointer)) {
            kit_ui::text_tooltip(ctx, kit, Id::new(("header tip", spot.placement.0, "time")), &time_reading(kit, app, spot, chooser), rect, false);
            return true;
        }
        if let Some(rect) = spot.controls.menu.filter(|rect| rect.contains(pointer)) {
            kit_ui::text_tooltip(ctx, kit, Id::new(("header tip", spot.placement.0, "menu")), crate::shell::WIDGET_SETTINGS, rect, true);
            return true;
        }
        if let Some(rect) = spot.controls.country.filter(|rect| rect.contains(pointer)) {
            let label = country_tooltip_text(kit, app, spot, chooser);
            if let Some(label) = label.as_deref().and_then(|label| chrome_controls::tip::adds(spot.controls.country_shown.as_deref(), label)) {
                kit_ui::text_tooltip(ctx, kit, Id::new(("header tip", spot.placement.0, "country")), label, rect, false);
                return true;
            }
        }
        if let Some(rect) = spot.controls.view_menu.filter(|rect| rect.contains(pointer)) {
            let label = spot.controls.view_label.as_deref().unwrap_or("Switch View");
            if let Some(label) = chrome_controls::tip::adds(spot.controls.view_shown.as_deref(), label) {
                kit_ui::text_tooltip(ctx, kit, Id::new(("header tip", spot.placement.0, "view")), label, rect, false);
                return true;
            }
        }
    }
    false
}

fn country_tooltip_text(kit: &Kit, app: &App, spot: &Spot, chooser: &CountryChooser<'_>) -> Option<String> {
    if let Some(placement) = app.pages().placement(spot.placement)
        && let Some(entry) = app.pages().catalogue().view(&placement.view)
        && let Some(option) = entry.options.iter().find(|opt| opt.kind == OptionKind::Countries)
        && let Some(OptionValue::Countries(tags)) = placement.options.get(&option.name)
        && tags.len() > 1
    {
        let limit = kit.c.country_tooltip_names_count as usize;
        let names: Vec<String> = tags.iter().take(limit).map(|tag| (chooser.name)(placement, tag).unwrap_or_else(|| tag.clone())).collect();
        let rest = tags.len().saturating_sub(limit);
        return Some(if rest > 0 { format!("{} and {rest} more", names.join(", ")) } else { names.join(", ") });
    }
    spot.controls.country_label.clone()
}

fn time_reading(kit: &Kit, app: &App, spot: &Spot, chooser: &CountryChooser<'_>) -> String {
    let measure = app.pages().placement(spot.placement).and_then(|placement| crate::catalogue::measure_label(&placement.view, &placement.options));
    let scope = country_tooltip_text(kit, app, spot, chooser).or_else(|| folded_country(app, spot, chooser));
    let time = time_tooltip_text(app, spot);
    measure.map(str::to_owned).into_iter().chain(scope).chain(std::iter::once(time)).collect::<Vec<_>>().join(" · ")
}

fn timed(app: &App, spot: &Spot) -> bool {
    app.pages().placement(spot.placement).and_then(|placement| crate::catalogue::find(&placement.view)).is_some_and(|view| !crate::catalogue::time_kinds(view).is_empty())
}

fn folded_country(app: &App, spot: &Spot, chooser: &CountryChooser<'_>) -> Option<String> {
    let placement = app.pages().placement(spot.placement)?;
    let tag = placement.options.values().find_map(|value| match value {
        OptionValue::Country(Some(tag)) => Some(tag),
        OptionValue::Countries(tags) if tags.len() == 1 => tags.first(),
        _ => None,
    })?;
    Some((chooser.name)(placement, tag).unwrap_or_else(|| tag.clone()))
}

fn time_tooltip_text(app: &App, spot: &Spot) -> String {
    let placed = app.pages().placement(spot.placement);
    let mode = placed.map(|p| p.time);
    let read = placed.and_then(|p| app.read_by(p.reads));
    let extent = read.map(|(branch, _)| branch.extent);
    match mode {
        Some(TimeMode::Follow) => match read.and_then(|(_, now)| now) {
            Some(hour) => format!("Live · data through {}", widget_core::date::format_date_time(hour)),
            None => "Live · follows playback".to_owned(),
        },
        Some(TimeMode::Campaign) => match extent {
            Some(ext) => format!("Whole campaign · {}", widget_core::date::format_date_range(ext.first, ext.last)),
            None => "Whole campaign".to_owned(),
        },
        Some(TimeMode::Pin(hour)) => match extent {
            Some(ext) if (ext.first..=ext.last).contains(&hour) => format!("Pinned · {}", widget_core::date::format_date_time(hour)),
            _ => app_base::chrome_host::PINNED_OUTSIDE.to_owned(),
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
        m.item(&MenuItem::new(label).disabled(true).checked(name == current).reserve_icon_slot(false));
    }
    if let Some(target) = focus_target {
        m.scope.autofocus(&target);
    }
    kit_ui::menu_keys(&m.ctx(), &enabled_ids);
}

fn header_rows_menu(m: &mut Menu<'_>, placement: &Placement, chooser: &CountryChooser<'_>, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    use crate::components::picker::{self, PickerConfig, PickerEntry};
    let Some((spec, many)) = crate::catalogue::header_rows(&placement.view) else { return };
    let Some(choices) = spec.kind.choices() else { return };
    let multi = matches!(spec.kind, views::OptionKind::Rows(_));
    let chosen: Vec<&str> = match placement.options.get(spec.name) {
        Some(OptionValue::Rows(keys)) => keys.iter().map(String::as_str).collect(),
        Some(OptionValue::Row(Some(key))) => vec![key.as_str()],
        _ => Vec::new(),
    };
    let (listed, error) = match chooser.listed(placement.id, spec.name) {
        Some(Ok(listed)) => (listed.as_ref(), None),
        Some(Err(why)) => (&[][..], Some(why.as_str())),
        None => (&[][..], Some(NOT_READ_YET)),
    };
    let follow = (!multi && choices.unset.follows()).then(|| automatic(&placement.view, spec.name).map_or_else(|| unset_summary(app_state::layout::Unset::Follow, spec.label), str::to_owned));
    let every = choices.every.map_or(spec.label, |(every, _)| every);
    let labels: Vec<std::borrow::Cow<'_, str>> = listed.iter().map(named).collect();
    let rows: Vec<(&views::choices::Listed, &str)> = listed.iter().zip(labels.iter().map(AsRef::as_ref)).collect();
    let mut entries: Vec<PickerEntry<'_>> = Vec::with_capacity(rows.len() + 1);
    if choices.every.is_some() {
        entries.push(picker::unset_entry(every, Icon::Layers, chosen.is_empty()));
    } else if let Some(follow) = follow.as_deref() {
        entries.push(picker::unset_entry(follow, Icon::Globe, chosen.is_empty()));
    }
    for (row, label) in chosen_first(&rows, &chosen, |(row, _)| row.key.as_str()) {
        entries.push(row_entry(row, label, chosen.contains(&row.key.as_str())));
    }
    let gone: Vec<String> = if listed.is_empty() { Vec::new() } else { chosen.iter().filter(|&&key| !listed.iter().any(|row| row.key == key)).map(|key| (*key).to_owned()).collect() };
    let head = chosen_head(many, chosen.len());
    let c = m.kit.c;
    let action = picker::picker(
        m,
        PickerConfig {
            id: Id::new(("header rows", placement.id.0, spec.name)),
            search_label: choices.find,
            search_placeholder: choices.find,
            max_height: m.kit.menu.picker_row_height * c.picker_shown_rows_count as f32,
            multi,
            loading: false,
            error,
            empty_message: NOTHING_TO_CHOOSE,
            no_match: crate::components::picker::NO_MATCHING_CHOICES,
            gone: &gone,
            autofocus_search: true,
            retry: false,
            head: Some(&head),
        },
        &entries,
    );
    if let Some(action) = action.filter(|action| !retried(action, acts)) {
        acts.push(set(Change::Option(spec.name.to_owned(), apply_picker_action(action, multi, &chosen, OptionValue::Row, OptionValue::Rows))));
        if !multi {
            m.scope.close();
        }
    }
}

fn row_entry<'a>(row: &'a views::choices::Listed, label: &'a str, selected: bool) -> crate::components::picker::PickerEntry<'a> {
    crate::components::picker::PickerEntry {
        key: row.key.as_str(),
        name: Some(label),
        name_missing: row.missing.as_deref(),
        tag: None,
        accessible: std::borrow::Cow::Borrowed(label),
        search: format!("{} {} {}", label.to_lowercase(), row.key.to_lowercase(), row.group.as_deref().unwrap_or_default().to_lowercase()),
        art: row.art.as_ref().map(|art| &art.handle),
        swatch: None,
        leading_icon: None,
        note: None,
        selected,
        is_unset: false,
        ruled: false,
    }
}

pub const MOVE_VIEW: &str = "Move";
pub const SHOWN_VIEWS: &str = "Shown views, top to bottom";

struct ViewRow<'a> {
    view: &'a ViewRef,
    item: MenuItem<'a>,
    stacked: Option<usize>,
}

fn view_rows<'a>(views: &'a [(ViewRef, String, Icon)], placement: &Placement, drawn: Option<&widget_core::ViewDrawn>) -> Vec<ViewRow<'a>> {
    let stack = placement.stacked();
    let fallback = drawn.and_then(|d| d.view).filter(|id| stack.len() == 1 && views.iter().any(|(view, ..)| &*view.view == *id));
    let mut rows: Vec<ViewRow<'a>> = views
        .iter()
        .map(|(view, label, icon)| {
            let stacked = match fallback {
                Some(id) => (view.view == id).then_some(0),
                None => stack.iter().position(|part| part.view == view.view),
            };
            let refused = drawn.is_some_and(|d| d.refused(&view.view).is_some());
            ViewRow { view, item: MenuItem::new(label).icon(*icon).checked(stacked.is_some()).disabled(refused && stacked.is_none()), stacked }
        })
        .collect();
    if stack.len() > 1 {
        rows.sort_by_key(|row| row.stacked.unwrap_or(usize::MAX));
    }
    rows
}

fn view_menu(m: &mut Menu<'_>, placement: &Placement, drawn: Option<&widget_core::ViewDrawn>, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    m.caption(popover_name(Popover::View));
    let views = own_views(&placement.view.kind);
    let rows_of = view_rows(&views, placement, drawn);
    let shown = placement.stacked().len();
    let sole = rows_of.iter().filter(|row| row.stacked.is_some()).count() == 1;
    let ctx = m.ctx();
    let held = Id::new(("view stack drag", placement.id.0));
    let dragging: Option<(usize, f32)> = ctx.data(|data| data.get_temp(held));
    let mut enabled_ids = Vec::new();
    let mut focus_target = None;
    let mut rows: Vec<egui::Rect> = Vec::with_capacity(rows_of.len());
    let mut dropped: Option<(usize, f32)> = None;
    for row in &rows_of {
        let label = row.item.label;
        m.row(0.0, |m| {
            let movable = shown > 1 && row.stacked.is_some();
            let grip = if movable {
                Some(m.grip(Id::new(("view grip", placement.id.0, row.view.view.as_str())), &format!("{MOVE_VIEW} {label}"), Availability::Open))
            } else {
                if shown > 1 {
                    let room = m.kit.icon_button().hit;
                    m.space_x(room);
                }
                None
            };
            if let (Some(grip), Some(at)) = (grip, row.stacked) {
                if grip.drag_started() {
                    ctx.data_mut(|data| data.insert_temp(held, (at, grip.rect.center().y)));
                }
                if dragging.is_some_and(|(from, _)| from == at) {
                    let y = grip.interact_pointer_pos().map(|pos| pos.y);
                    if let Some(y) = y {
                        ctx.data_mut(|data| data.insert_temp(held, (at, y)));
                    }
                    if grip.drag_stopped() {
                        dropped = dragging.map(|(from, was)| (from, y.unwrap_or(was)));
                        ctx.data_mut(|data| data.remove::<(usize, f32)>(held));
                    }
                }
            }
            let response = m.item_as(Id::new(("view row", placement.id.0, row.view.view.as_str())), &row.item);
            rows.push(response.rect);
            if row.item.disabled {
                return;
            }
            enabled_ids.push(response.id);
            if focus_target.is_none() || row.stacked.is_some() {
                focus_target.get_or_insert(response.clone());
            }
            if response.clicked() && !(sole && row.stacked.is_some()) {
                acts.push(set(Change::Stack(app_base::stack::toggled(placement, &row.view.view))));
            }
        });
    }
    if let Some((_, y)) = dragging.filter(|_| shown > 1) {
        let to = rows.iter().take(shown).position(|rect| y < rect.center().y).unwrap_or(shown);
        if let (Some(first), Some(line)) = (rows.first(), rows.get(to).map(|rect| rect.top()).or_else(|| rows.get(shown.saturating_sub(1)).map(|rect| rect.bottom()))) {
            let kit = &m.kit;
            m.ui.painter().hline(first.x_range(), line, egui::Stroke::new(kit.c.control_stroke, kit.ink(kit.c.primary_band)));
        }
    }
    if let Some((from, y)) = dropped {
        let to = rows.iter().take(shown).position(|rect| y < rect.center().y).unwrap_or(shown);
        let to = if to > from { to - 1 } else { to }.min(shown.saturating_sub(1));
        if to != from {
            acts.push(set(Change::Stack(app_base::stack::moved(placement, from, to))));
        }
    }
    if let Some(target) = focus_target {
        m.scope.autofocus(&target);
    }
    kit_ui::menu_keys(&m.ctx(), &enabled_ids);
}

pub const PERCENT: &str = widget_core::format::PERCENT_SIGN;

fn in_settings(view: &ViewRef, option: &OptionEntry) -> bool {
    let measured = crate::catalogue::measure(view).is_some_and(|spec| spec.name == option.name) || crate::catalogue::header_rows(view).is_some_and(|(spec, _)| spec.name == option.name);
    !measured && option.name != views::common::TOP.name && option.name != views::chart::WINDOW.name && option.name != widget_core::legend_toggle::OPTION && option.name != views::flow::PERIOD.name && option.name != views::flow::SINCE.name && option.name != views::flow::UNTIL.name && !matches!(option.kind, OptionKind::Country | OptionKind::Countries)
}

fn legend_first(mut chart: Vec<&OptionEntry>) -> Vec<&OptionEntry> {
    let rank = |option: &&OptionEntry| [views::common::HIGHLIGHT.name, views::common::RANK_CHANGES.name, views::common::NAMES.name, views::chart::LEGEND.name].iter().position(|name| *name == option.name).unwrap_or(usize::MAX);
    chart.sort_by_key(rank);
    chart
}

pub const USE_DEFAULT: &str = "Use Default";

pub fn use_default(label: &str) -> String {
    format!("{USE_DEFAULT} ({label})")
}

pub struct Inherit {
    pub label: String,
    pub value: OptionValue,
    pub overridden: bool,
}

impl Inherit {
    pub fn tip(&self) -> Option<String> {
        self.overridden.then(|| use_default(&self.label))
    }
}

pub fn value_label_of_switch(on: bool) -> &'static str {
    app_state::widget_defaults::Key::Highlight.value_label(if on { "on" } else { "off" })
}

pub fn value_label(view: &ViewRef, option: &OptionEntry, value: &OptionValue) -> String {
    match value {
        OptionValue::Choice(choice) => crate::catalogue::choice_label(view, &option.name, choice).map_or_else(|| choice.clone(), str::to_owned),
        OptionValue::Toggle(on) => value_label_of_switch(*on).to_owned(),
        OptionValue::Count(Some(count)) => count.to_string(),
        OptionValue::Count(None) => ALL_COUNTRIES.to_owned(),
        OptionValue::Country(None) => SELECTED_COUNTRY.to_owned(),
        OptionValue::NoCountry => NONE.to_owned(),
        OptionValue::Country(Some(tag)) => tag.clone(),
        OptionValue::Text(text) => text.clone(),
        OptionValue::Number(_) | OptionValue::Countries(_) | OptionValue::Row(_) | OptionValue::Rows(_) => String::new(),
    }
}

pub fn inherit(catalogue: &app_state::layout::Catalogue, placement: &Placement, option: &OptionEntry) -> Option<Inherit> {
    app_state::widget_defaults::bound(option)?;
    let value = catalogue.followed_default(option);
    Some(Inherit { label: value_label(&placement.view, option, &value), value, overridden: placement.options.contains_key(&option.name) })
}

fn in_chart(view: &ViewRef, option: &OptionEntry) -> bool {
    let produced = native_production::produced_view::widget(&view.kind).is_some() && option.name == native_production::produced_view::SPLIT.name;
    let breakdown = crate::catalogue::find(view).is_some_and(|found| found.family == views::Family::Breakdown) && views::breakdown::CHART.contains(&option.name.as_str());
    let look = [views::common::HIGHLIGHT.name, views::common::RANK_CHANGES.name, views::common::NAMES.name].contains(&option.name.as_str());
    look || produced || breakdown || views::chart::CHART.contains(&option.name.as_str()) || views::table::LOOK.contains(&option.name.as_str())
}

fn sub_popover<R>(m: &mut Menu<'_>, config: PopoverConfig<'_>, add: impl FnOnce(&mut Menu<'_>) -> R) -> Option<R> {
    let (ctx, kit) = (m.ctx(), m.kit.clone());
    let id = config.id;
    let sub = crate::menu::popover(&ctx, &kit, config, add);
    m.scope.child(&ctx, &sub);
    if sub.closed {
        kit_ui::popover_close(&ctx, id, false);
    }
    Some(sub.inner)
}

fn folded(spot: &Spot, placement: &Placement, entry: &ViewEntry) -> Vec<Popover> {
    let countried = !crate::catalogue::header_replaces_country(&placement.view) && app_state::layout::Catalogue::shown(entry, &placement.options).iter().any(|option| matches!(option.kind, OptionKind::Country | OptionKind::Countries));
    let measured = crate::catalogue::measure_label(&placement.view, &placement.options).is_some()
        || (!region_picker(&placement.view) && crate::catalogue::header_rows_label(&placement.view, &placement.options, |_| None, None).is_some());
    let switched = own_views(&placement.view.kind).len() > 1;
    let timed = crate::catalogue::find(&placement.view).is_some_and(|view| crate::catalogue::time_kinds(view).len() > 1);
    let header_drawn = spot.controls.menu.is_some();
    [(measured && spot.controls.measure.is_none(), Popover::Measure), (switched && spot.controls.view_menu.is_none(), Popover::View), (timed && spot.controls.time.is_none(), Popover::Time), (countried && spot.controls.country.is_none(), Popover::Countries)]
        .into_iter()
        .filter_map(|(folded, popover)| (header_drawn && folded).then_some(popover))
        .collect()
}

fn folded_expand(spot: &Spot, expanded: Option<PlacementId>, editing: bool) -> Option<widget_core::Expand> {
    let folded = spot.controls.menu.is_some() && spot.controls.expand.is_none() && !editing;
    folded.then_some(if expanded == Some(spot.placement) { widget_core::Expand::Restore } else { widget_core::Expand::Expand })
}

pub fn expand_key(keymap: &app_state::keys::Keymap, expand: widget_core::Expand) -> Option<app_state::keys::Chord> {
    app_state::keys::expand_key(keymap, expand == widget_core::Expand::Restore)
}

type Folded<'a> = (&'a [Popover], Option<&'a str>, Option<(widget_core::Expand, Option<app_state::keys::Chord>)>, Option<&'a widget_core::ViewDrawn>);

fn region_picker(view: &ViewRef) -> bool {
    crate::catalogue::header_rows(view).is_some_and(|(spec, _)| spec.name == views::lanes::PICKS)
}

fn add_rows(m: &mut Menu<'_>, placement: &Placement, entry: &ViewEntry, acts: &mut Vec<Act>) {
    let Some(view) = crate::catalogue::find(&placement.view) else { return };
    match view.family {
        views::Family::HeatMatrix if app_state::layout::Catalogue::countries_option(entry).is_some() => {
            if m.item(&MenuItem::new(ADD_COUNTRY).icon(Icon::Plus)).clicked() {
                m.ctx().data_mut(|data| data.insert_temp(add_country_key(placement.id), true));
                acts.push(frames(FramesEvent::Open(placement.id, Popover::Countries)));
            }
        }
        views::Family::HeatLanes if region_picker(&placement.view) => {
            if m.item(&MenuItem::new("Add Region…").icon(Icon::Plus)).clicked() {
                acts.push(frames(FramesEvent::Open(placement.id, Popover::Measure)));
            }
        }
        _ => {}
    }
}

fn folded_rows(m: &mut Menu<'_>, placement: &Placement, (folded, measured, expand, drawn): Folded<'_>, acts: &mut Vec<Act>) {
    for &popover in folded {
        let (current, icon) = match popover {
            Popover::Measure => (crate::catalogue::measure_label(&placement.view, &placement.options).map(str::to_owned).or_else(|| measured.map(str::to_owned)), Icon::Sliders),
            Popover::View => {
                let views = own_views(&placement.view.kind);
                let drawn = drawn.and_then(|d| views.iter().position(|(view, ..)| Some(&*view.view) == d.view));
                drawn.or_else(|| views.iter().position(|(view, ..)| *view == placement.view)).map_or((None, Icon::Layers), |at| (Some(views[at].1.clone()), views[at].2))
            }
            Popover::Time => (None, Icon::Clock),
            Popover::Countries => (None, Icon::Flag),
            Popover::Settings => continue,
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
    if let Some((expand, key)) = expand
        && m.item(&MenuItem::new(expand.label()).icon(expand.icon()).key(key)).clicked()
    {
        acts.push(Act::app(AppEvent::Expand(app_state::frame::Expand::Toggle(placement.id))));
        m.scope.close();
    }
    if !folded.is_empty() || expand.is_some() {
        m.separator();
    }
}

#[expect(clippy::too_many_arguments, reason = "settings popover writes a placement's data options and its widget options")]
fn settings(m: &mut Menu<'_>, app: &App, placement: &Placement, entry: &ViewEntry, chooser: &CountryChooser<'_>, table: Option<&widget_models::table::Menu>, (drilled, held, sibling): (Option<&(Vec<String>, String)>, &[widget_core::HeldOption], Option<&Placement>), folded: Folded<'_>, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    let id = placement.id;
    let title = app.pages().title(placement);
    let catalogue = app.pages().catalogue();
    let reset = catalogue.reset_target(placement).is_some_and(|target| target != *placement).then_some(RESET_WIDGET);
    let editing = editing(app).is_some();
    let actions = PopoverHeadingActions {
        add: drilled.map(|_| ADD_AS_WIDGET),
        export: (!editing).then_some(crate::export::dialog::EXPORT_WIDGET),
        reset,
        delete: editing.then_some(REMOVE),
        close: CLOSE,
    };
    let head = m.heading(&title, actions);
    if head.add && let Some((root, _)) = drilled {
        acts.push(pages(match sibling {
            Some(drawn) => PagesEvent::AddDrawn(Box::new(drawn.clone())),
            None => PagesEvent::AddRooted { source: id, root: root.clone() },
        }));
        m.scope.close();
    }
    if head.export {
        acts.push(Act::app(AppEvent::ExportOf(app_state::export::Target::Widget(app.pages().shown().clone(), id))));
        if let Some((path, title)) = drilled {
            let drill = app_state::export::Drill { path: path.clone(), title: title.clone(), drawn: sibling.cloned() };
            acts.push(Act::app(AppEvent::Export(app_state::export::ExportEvent::Drilled(Some(drill)))));
        }
        m.scope.close();
    }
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
    let resolved = catalogue.resolved(placement);
    let chosen = with_path(&resolved, drilled, &placement.root);
    let control = |m: &mut Menu<'_>, option: &OptionEntry| option_control(m, &placement.view, option, resolved.get(&option.name), &chosen, held_why(held, &option.name), inherit(catalogue, placement, option).as_ref());
    let (chart, data): (Vec<&OptionEntry>, Vec<&OptionEntry>) = app_state::layout::Catalogue::shown(entry, &resolved).into_iter().filter(|option| in_settings(&placement.view, option)).partition(|option| in_chart(&placement.view, option));
    let (kinds, data): (Vec<&OptionEntry>, Vec<&OptionEntry>) = data.into_iter().partition(|option| views::table::kinds::section(&option.name).is_some());
    let (typed, data): (Vec<&OptionEntry>, Vec<&OptionEntry>) = data.into_iter().partition(|option| matches!(option.kind, OptionKind::Text { .. }));
    for option in typed {
        if let Some(value) = control(m, option) {
            acts.push(set(Change::Option(option.name.clone(), value)));
        }
    }
    if !kinds.is_empty() {
        m.caption("Filters");
        for &(caption, names) in views::table::kinds::SECTIONS {
            let options = names.iter().filter_map(|name| kinds.iter().copied().find(|option| option.name == *name));
            if let Some(change) = toggle_group(m, id, caption, options, &resolved, table) {
                acts.push(set(change));
            }
        }
    }
    add_rows(m, placement, entry, acts);
    let board = &native_wars::scoreboard_table::TABLE;
    let scoreboard = placement.view.kind == board.kind && placement.view.view == board.view;
    let mut measures = Vec::new();
    for option in data {
        let next = match option.kind {
            OptionKind::Toggle { .. } if scoreboard => {
                measures.push(option);
                continue;
            }
            OptionKind::Row { unset } | OptionKind::Rows { unset } => rows_option(m, placement, option, unset, chooser),
            _ => control(m, option),
        };
        if let Some(value) = next {
            acts.push(set(Change::Option(option.name.clone(), value)));
        }
    }
    if !measures.is_empty() && let Some(change) = toggle_group(m, id, "Measures", measures, &resolved, None) {
        acts.push(set(change));
    }
    match table {
        Some(menu) => {
            let (highlight, chart): (Vec<&OptionEntry>, Vec<&OptionEntry>) = chart.into_iter().partition(|option| option.name == views::common::HIGHLIGHT.name);
            let ctx = m.ctx();
            let reveal = menu.heads && crate::table_choices::revealing(&ctx, id);
            let group = option_group_id(id, crate::table_menu::COLUMNS);
            let was_open = open_group(&ctx, id) == Some(group);
            if menu.heads {
                let on = menu.columns.iter().filter(|column| column.shown).count();
                if option_group(m, id, crate::table_menu::COLUMNS, on, menu.columns.len(), reveal) {
                    crate::table_menu::columns(m, menu, acts, set);
                }
            }
            if !reveal || (was_open && m.reveal_top(group)) {
                crate::table_choices::revealed(&ctx, id);
            }
            crate::table_menu::table(
                m,
                menu,
                acts,
                set,
                |m, acts| {
                    for option in &chart {
                        if let Some(value) = control(m, option) {
                            acts.push(set(Change::Option(option.name.clone(), value)));
                        }
                    }
                },
                |m, acts| {
                    for option in &highlight {
                        if let Some(value) = control(m, option) {
                            acts.push(set(Change::Option(option.name.clone(), value)));
                        }
                    }
                },
            );
        }
        None => {
            if crate::catalogue::find(&placement.view).is_none_or(|view| view.family != views::Family::Table) {
                crate::table_choices::revealed(&m.ctx(), id);
            }
            for option in legend_first(chart) {
                if let Some(value) = control(m, option) {
                    acts.push(set(Change::Option(option.name.clone(), value)));
                }
            }
        }
    }
    m.separator();
    let ctx = m.ctx();
    let field_id = Id::new(("title", id.0));
    let mut named = drafted(&ctx, field_id, placement.title.clone().unwrap_or_default());
    let built_in = app.pages().catalogue().built_in_title(placement);
    let field = m.setting_row_filled(TITLE, |m| m.field(field_id, &mut named, TITLE, &built_in, None));
    keep(&ctx, field_id, &named);
    let given = (!named.trim().is_empty()).then(|| named.trim().to_owned());
    if field.lost_focus() && given != placement.title {
        acts.push(set(Change::Title(given)));
    }
    campaign_field(m, app, placement, acts, set);
    if let Some(zoom) = zoom_row(m, placement) {
        acts.push(set(Change::Zoom(zoom)));
    }
}

fn with_path(options: &std::collections::BTreeMap<String, OptionValue>, drilled: Option<&(Vec<String>, String)>, root: &[String]) -> std::collections::BTreeMap<String, OptionValue> {
    let mut chosen = options.clone();
    let path = drilled.map_or(root, |(path, _)| path.as_slice());
    let ids: Vec<&str> = path.iter().map(String::as_str).filter(|id| !id.starts_with(widget_core::drill::LABEL)).collect();
    chosen.insert(native_production::produced_view::DRILL_PATH.to_owned(), OptionValue::Choice(ids.join("/")));
    chosen
}

fn greyed(view: &ViewRef, option: &str, choice: Option<&str>, lookup: &dyn Fn(&str) -> Option<String>) -> Option<&'static str> {
    [native_production::losses_view::greyed, native_wars::casualty_breakdown::greyed, native_production::produced_view::greyed].into_iter().find_map(|rule| rule(&view.kind, option, choice, lookup))
}

pub fn zoom_text(value: f64) -> String {
    format!("{}{PERCENT}", value.round())
}

fn zoom_row(m: &mut Menu<'_>, placement: &Placement) -> Option<u16> {
    let zoom = placement.zoom;
    let range = app_state::layout::ZOOMS;
    let mut value = f64::from(zoom);
    let steps = Steps { low: f64::from(*range.start()), high: f64::from(*range.end()), step: 1.0, text: &zoom_text };
    let slider = m.setting_row(ZOOM, Height::Row, |m| m.range(Id::new(("zoom", placement.id.0)), &mut value, &steps, ZOOM, Availability::Open));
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

fn row_order(option: &OptionEntry) -> bool {
    matches!(option.name.as_str(), views::lanes::ORDER | widget_models::heat::MATRIX_ORDER)
}

fn rows_option(m: &mut Menu<'_>, placement: &Placement, option: &OptionEntry, unset: app_state::layout::Unset, chooser: &CountryChooser<'_>) -> Option<OptionValue> {
    use crate::components::picker::{self, PickerConfig, PickerEntry};
    let c = m.kit.c;
    let (_, choices) = crate::catalogue::choices(&placement.view, &option.name)?;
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
    let every = if row_order(option) { Some(("Automatic", "Automatic")) } else { choices.every };
    let unset_label = match (every, multi, unset) {
        (Some((every, _)), ..) => every.to_owned(),
        (None, true, _) => CLEAR_COUNTRIES.to_owned(),
        (None, false, app_state::layout::Unset::Follow) => automatic(&placement.view, &option.name).map_or_else(|| unset_summary(unset, &option.label), str::to_owned),
        (None, false, _) => CLEAR_COUNTRY.to_owned(),
    };
    let summary = match chosen.as_slice() {
        [] => every.map_or_else(|| automatic(&placement.view, &option.name).map_or_else(|| unset_summary(unset, &option.label), str::to_owned), |(_, all)| all.to_owned()),
        [one] => label_of(one),
        many => format!("{} {CHOSEN}", many.len()),
    };
    let menu_id = Id::new(("rows menu", placement.id.0, option.name.as_str()));
    let ctx = m.ctx();
    let open = kit_ui::popover_is_open(&ctx, menu_id);
    let button = m.setting_row(&option.label, Height::Row, |m| m.select_trigger(menu_id.with("button"), &option.label, &summary, None, open));
    if button.clicked() {
        kit_ui::popover_toggle(&ctx, menu_id, Some(button.id));
    }
    if !kit_ui::popover_is_open(&ctx, menu_id) {
        return None;
    }
    let labels: Vec<std::borrow::Cow<'_, str>> = listed.iter().map(named).collect();
    let rows: Vec<(&views::choices::Listed, &str)> = listed.iter().zip(labels.iter().map(AsRef::as_ref)).collect();
    let mut entries: Vec<PickerEntry<'_>> = Vec::with_capacity(rows.len() + 1);
    entries.push(picker::unset_entry(&unset_label, if row_order(option) { Icon::Undo } else { Icon::Globe }, chosen.is_empty()));
    for (row, label) in chosen_first(&rows, &chosen, |(row, _)| row.key.as_str()) {
        let selected = chosen.contains(&row.key.as_str());
        if chooser.offered(placement.id, &option.name, row, selected) {
            entries.push(row_entry(row, label, selected));
        }
    }
    let gone: Vec<String> = if listed.is_empty() { Vec::new() } else { chosen.iter().filter(|&&key| !listed.iter().any(|row| row.key == key)).map(|key| (*key).to_owned()).collect() };
    let head = chosen_head(&option.label, chosen.len());
    let config = PopoverConfig::new(menu_id, AnchorRect::of(button.rect), &option.label).align(PopoverAlign::End).width(c.widget_countries_width).padding(Vec2::splat(c.widget_menu_pad)).opener(Some(button.id));
    let picker_height = m.kit.menu.picker_row_height * c.picker_shown_rows_count as f32;
    sub_popover(m, config, |s| {
        let action = picker::picker(
            s,
            PickerConfig {
                id: menu_id.with("picker"),
                search_label: choices.find,
                search_placeholder: choices.find,
                max_height: picker_height,
                multi,
                loading: false,
                error,
                empty_message: NOTHING_TO_CHOOSE,
                no_match: crate::components::picker::NO_MATCHING_CHOICES,
                gone: &gone,
                autofocus_search: true,
                retry: false,
                head: Some(&head),
            },
            &entries,
        );
        let action = action.filter(|action| !matches!(action, crate::components::picker::PickerAction::Retry | crate::components::picker::PickerAction::Details(_)))?;
        if !multi {
            s.scope.close();
        }
        Some(apply_picker_action(action, multi, &chosen, OptionValue::Row, OptionValue::Rows))
    })
    .flatten()
}

fn held_why<'a>(held: &'a [widget_core::HeldOption], option: &str) -> Option<&'a str> {
    held.iter().find(|held| &*held.option == option).map(|held| &*held.why)
}

pub fn option_control(m: &mut Menu<'_>, view: &ViewRef, option: &OptionEntry, value: Option<&OptionValue>, chosen: &std::collections::BTreeMap<String, OptionValue>, held: Option<&str>, inherit: Option<&Inherit>) -> Option<OptionValue> {
    match &option.kind {
        OptionKind::Choice { choices, default } => {
            let labelled = crate::catalogue::labelled(view, &option.name);
            let shown: Vec<(&str, &str)> = choices.iter().map(|name| (name.as_str(), labelled.iter().find(|(known, _)| known == name).map_or(name.as_str(), |(_, label)| *label))).collect();
            let lookup = |name: &str| match chosen.get(name) {
                Some(OptionValue::Choice(c)) => Some(c.clone()),
                Some(OptionValue::Toggle(on)) => Some(if *on { "on" } else { "off" }.to_owned()),
                _ => None,
            };
            let greyed: Vec<Option<&str>> = shown.iter().map(|(name, _)| held.or_else(|| greyed(view, &option.name, Some(name), &lookup))).collect();
            choice_option(m, &option.label, &shown, default, value, &greyed, inherit)
        }
        OptionKind::Toggle { default } => {
            let lookup = |name: &str| match chosen.get(name) {
                Some(OptionValue::Choice(c)) => Some(c.clone()),
                Some(OptionValue::Toggle(on)) => Some(if *on { "on" } else { "off" }.to_owned()),
                _ => None,
            };
            toggle_option(m, &option.label, *default, value, held.or_else(|| greyed(view, &option.name, None, &lookup)), inherit)
        }
        OptionKind::Count { min, max, default } => {
            let tip = inherit.and_then(Inherit::tip);
            if m.caption_edited(Id::new(("use default", option.label.as_str())), &option.label, tip.as_deref()) {
                return inherit.map(|inherit| inherit.value.clone());
            }
            count_option(m, &option.label, *min, *max, *default, value)
        }
        OptionKind::Number { min, max } => {
            m.caption(&option.label);
            number_option(m, &option.label, *min..=*max, value)
        }
        OptionKind::Text { max } => text_option(m, &option.label, *max, value),
        OptionKind::Country | OptionKind::Countries | OptionKind::Row { .. } | OptionKind::Rows { .. } | OptionKind::Keys => None,
    }
}

fn text_option(m: &mut Menu<'_>, label: &str, max: u16, value: Option<&OptionValue>) -> Option<OptionValue> {
    let held = match value {
        Some(OptionValue::Text(text)) => text.as_str(),
        _ => "",
    };
    let mut text = held.to_owned();
    m.field(Id::new(("text option", label)), &mut text, label, label, Some(crate::icons::Icon::Search));
    let text: String = text.chars().take(usize::from(max)).collect();
    (text != held).then_some(OptionValue::Text(text))
}

fn automatic(view: &ViewRef, option: &str) -> Option<&'static str> {
    match crate::catalogue::choices(view, option)?.1.unset {
        views::Unset::Scoped(views::Scoped { follow: Some(_), automatic, .. }) => Some(automatic),
        _ => None,
    }
}

fn unset_summary(unset: app_state::layout::Unset, label: &str) -> String {
    match unset {
        app_state::layout::Unset::Follow => format!("{FOLLOW_HEADER}’s {label}"),
        app_state::layout::Unset::Choose => "None".to_owned(),
        app_state::layout::Unset::Every => "All".to_owned(),
    }
}

fn padded<R>(m: &mut Menu<'_>, add: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    let c = m.kit.c;
    m.boxed(taffy::Style { padding: build::pad(m.kit.menu.pad_x, m.kit.menu.pad_y), ..build::column(c.menu_item_gap) }, add)
}

fn choice_option(m: &mut Menu<'_>, label: &str, choices: &[(&str, &str)], default: &str, value: Option<&OptionValue>, greyed: &[Option<&str>], inherit: Option<&Inherit>) -> Option<OptionValue> {
    let tip = inherit.and_then(Inherit::tip);
    let saved = match value {
        Some(OptionValue::Choice(choice)) => choice.as_str(),
        _ => default,
    };
    let open = |name: &str| choices.iter().position(|(n, _)| *n == name).is_none_or(|at| greyed.get(at).copied().flatten().is_none());
    let current = if open(saved) { saved } else { choices.iter().map(|(n, _)| *n).find(|n| open(n)).unwrap_or(saved) };
    let labels: Vec<&str> = choices.iter().map(|(_, shown)| *shown).collect();
    let menu_id = Id::new(("choice menu", label));
    if choices.len() <= m.kit.c.popover_inline_view_count as usize && seg_fits(m, &labels) {
        if m.caption_edited(menu_id.with("use default"), label, tip.as_deref()) {
            return inherit.map(|inherit| inherit.value.clone());
        }
        let at = choices.iter().position(|(name, _)| *name == current);
        let held: Vec<usize> = (0..choices.len()).filter(|&i| greyed.get(i).copied().flatten().is_some()).collect();
        let picked = padded(m, |m| m.segments(menu_id, &Segments::new(label, &labels, at).full().held(&held)));
        return picked.and_then(|chosen| choices.get(chosen)).filter(|(name, _)| *name != current).map(|(name, _)| OptionValue::Choice((*name).to_owned()));
    }
    let shown = choices.iter().find(|(name, _)| *name == current).map_or(current, |(_, shown)| *shown);
    let ctx = m.ctx();
    let open = kit_ui::popover_is_open(&ctx, menu_id);
    let (used, button) = m.setting_row_edited(menu_id.with("use default"), label, tip.as_deref(), |m| m.select_trigger(menu_id.with("button"), label, shown, None, open));
    if used {
        return inherit.map(|inherit| inherit.value.clone());
    }
    if button.clicked() {
        kit_ui::popover_toggle(&ctx, menu_id, Some(button.id));
    }
    if !kit_ui::popover_is_open(&ctx, menu_id) {
        return None;
    }
    let c = m.kit.c;
    let config = PopoverConfig::new(menu_id, AnchorRect::of(button.rect), label).align(PopoverAlign::End).min_width(c.widget_menu_min_width).padding(Vec2::splat(c.widget_menu_pad)).opener(Some(button.id));
    let overridden = inherit.is_some_and(|inherit| inherit.overridden);
    sub_popover(m, config, |s| {
        let mut out = None;
        let mut rows = Vec::new();
        if let Some(inherit) = inherit {
            let following = !inherit.overridden;
            let response = s.item(&MenuItem::new(&use_default(&inherit.label)).checked(following).reserve_icon_slot(false));
            rows.push(response.id);
            if following {
                s.scope.autofocus(&response);
            }
            if response.clicked() {
                if inherit.overridden {
                    out = Some(inherit.value.clone());
                }
                s.scope.close();
            }
            s.separator();
        }
        for (at, (name, shown)) in choices.iter().enumerate() {
            let checked = *name == current && (inherit.is_none() || overridden);
            let item = MenuItem::new(shown).checked(checked).reserve_icon_slot(false).disabled(greyed.get(at).copied().flatten().is_some());
            let response = s.item(&item);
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
    let inner = c.widget_settings_width - c.widget_menu_pad - c.widget_menu_pad - m.kit.menu.pad_x - m.kit.menu.pad_x;
    let room = (inner - c.tab_track_pad - c.tab_track_pad - c.tab_gap * (count - 1.0)) / count;
    labels.iter().all(|text| m.width(text, c.tab_font) + c.tab_pad_x + c.tab_pad_x <= room)
}

fn toggle_option(m: &mut Menu<'_>, label: &str, default: bool, value: Option<&OptionValue>, held: Option<&str>, inherit: Option<&Inherit>) -> Option<OptionValue> {
    let on = match value {
        Some(OptionValue::Toggle(on)) => *on,
        _ => default,
    };
    let id = Id::new(("toggle option", label));
    let availability = held.map_or(Availability::Open, |_| Availability::Held(""));
    let tip = inherit.and_then(Inherit::tip);
    let (used, flip) = m.setting_row_edited(id.with("use default"), label, tip.as_deref(), |m| m.switch(id, on, label, availability));
    if used {
        return inherit.map(|inherit| inherit.value.clone());
    }
    flip.to.map(OptionValue::Toggle)
}

fn thousands(n: u64) -> String {
    let value = widget_core::Value::known(widget_core::Fixed::from(i64::try_from(n).unwrap_or(i64::MAX)));
    widget_core::fact::printed(&value, &widget_core::Format::Integer).drawn
}

fn option_group_id(placement: PlacementId, caption: &str) -> Id {
    Id::new(("option group", placement.0, caption))
}

fn option_groups_key(placement: PlacementId) -> Id {
    Id::new(("widget option groups", placement.0))
}

fn open_group(ctx: &egui::Context, placement: PlacementId) -> Option<Id> {
    ctx.data(|data| data.get_temp::<Id>(option_groups_key(placement)))
}

fn option_group(m: &mut Menu<'_>, placement: PlacementId, caption: &str, on: usize, total: usize, reveal: bool) -> bool {
    let ctx = m.ctx();
    let key = option_groups_key(placement);
    let id = option_group_id(placement, caption);
    if m.scope.just_opened {
        ctx.data_mut(|data| data.remove::<Id>(key));
    }
    if reveal {
        ctx.data_mut(|data| data.insert_temp(key, id));
    }
    let open = open_group(&ctx, placement);
    let c = m.kit.c;
    let expanded = open == Some(id);
    let count = format!("{on} / {total}");
    let (group, ()) = m.disclosure(id, caption, expanded, Height::Row, |m| m.text(&count, TypeRole::Label, c.overlay_quiet_ink));
    ctx.accesskit_node_builder(id, |node| node.set_description(crate::settings_map::parts_count(on, total)));
    if group.clicked() {
        ctx.data_mut(|data| {
            if expanded {
                data.remove::<Id>(key);
            } else {
                data.insert_temp(key, id);
            }
        });
        ctx.request_repaint();
    }
    expanded
}

fn toggle_group<'a>(m: &mut Menu<'_>, placement: PlacementId, caption: &str, options: impl IntoIterator<Item = &'a OptionEntry>, resolved: &std::collections::BTreeMap<String, OptionValue>, table: Option<&widget_models::table::Menu>) -> Option<Change> {
    let mut shown = Vec::new();
    for option in options {
        let OptionKind::Toggle { default } = option.kind else { continue };
        let on = match resolved.get(&option.name) {
            Some(OptionValue::Toggle(on)) => *on,
            _ => default,
        };
        shown.push((option, on));
    }
    let on = shown.iter().filter(|(_, enabled)| *enabled).count();
    if shown.is_empty() || !option_group(m, placement, caption, on, shown.len(), false) {
        return None;
    }
    let c = m.kit.c;
    let menu = m.kit.menu;
    let mut change = None;
    for (option, on) in shown {
        let id = Id::new(("group toggle", placement.0, option.name.as_str()));
        let state = build::RowState { selected: on, check: true, ..Default::default() };
        let mut style = taffy::Style { padding: build::pad(menu.pad_x, menu.pad_y), ..build::row(menu.gap) };
        style.padding.left = taffy::prelude::length(menu.pad_x + menu.icon);
        style.min_size.height = taffy::prelude::length(menu.row_height);
        let (row, ()) = m.menu_row(id, &state, style, |m, _| {
            m.label(&option.label, TypeRole::Body, c.row_ink, false);
            if let Some(n) = table.and_then(|menu| menu.count(&option.name)) {
                m.text(&thousands(n), TypeRole::Label, c.overlay_quiet_ink);
            }
        });
        chrome_controls::access::pressed(&row, &option.label, on, Availability::Open);
        if row.clicked() {
            change = Some(Change::Option(option.name.clone(), OptionValue::Toggle(!on)));
        }
    }
    change
}

fn count_text(value: f64) -> String {
    (value.round() as u32).to_string()
}


fn count_option(m: &mut Menu<'_>, label: &str, min: u32, max: u32, default: Option<u32>, value: Option<&OptionValue>) -> Option<OptionValue> {
    let current = match value {
        Some(OptionValue::Count(count)) => *count,
        _ => default,
    };
    let mut shown = f64::from(current.unwrap_or(min));
    let steps = Steps { low: f64::from(min), high: f64::from(max), step: 1.0, text: &count_text };
    let response = padded(m, |m| m.row(m.kit.menu.gap, |m| m.range(Id::new(("count option", label)), &mut shown, &steps, label, Availability::Open)));
    let next = Some(shown.round() as u32);
    (response.changed() && next != current).then_some(OptionValue::Count(next))
}

pub const NUMBER_UNSET: &str = "Empty Fits The Data";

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
pub const EVERY_COUNTRY: &str = "All Countries Shown";
pub const CHOOSE_BY: &str = "Choose Countries By";
pub const MEMBERS: &str = "Members";
const MULTI_MODES: &[(MultiMode, &str)] = &[(MultiMode::Top, TOP_COUNTRIES), (MultiMode::Choose, CHOOSE_COUNTRIES), (MultiMode::Groups, GROUPS)];

fn add_country_key(placement: PlacementId) -> Id {
    Id::new(("add country from settings", placement.0))
}

fn country_options<'e>(entry: &'e ViewEntry, placement: &Placement) -> impl Iterator<Item = &'e OptionEntry> {
    let header = crate::catalogue::header_rows(&placement.view).map(|(spec, _)| spec.name);
    app_state::layout::Catalogue::shown(entry, &placement.options).into_iter().filter(move |option| match option.kind {
        OptionKind::Country | OptionKind::Countries => true,
        OptionKind::Row { .. } | OptionKind::Rows { .. } => Some(option.name.as_str()) != header && !row_order(option),
        _ => false,
    })
}

fn named(row: &views::choices::Listed) -> std::borrow::Cow<'_, str> {
    match &row.group {
        Some(group) => std::borrow::Cow::Owned(format!("{} · {group}", row.label)),
        None => std::borrow::Cow::Borrowed(row.label.as_str()),
    }
}

pub(crate) fn retried(action: &crate::components::picker::PickerAction, acts: &mut Vec<Act>) -> bool {
    use crate::components::picker::PickerAction;
    match action {
        PickerAction::Retry => acts.push(Act::RetryCountries),
        PickerAction::Details(detail) => acts.push(Act::ShowDetail(crate::chrome::FailureDetail { title: crate::components::picker::COUNTRIES_UNAVAILABLE.to_owned(), detail: detail.clone() })),
        PickerAction::Unset | PickerAction::Choose(_) => return false,
    }
    true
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
        (PickerAction::Retry | PickerAction::Details(_), false) => one(chosen.first().map(|key| (*key).to_owned())),
        (PickerAction::Retry | PickerAction::Details(_), true) => many(chosen.iter().map(|key| (*key).to_owned()).collect()),
    }
}

fn multi_mode_bar(m: &mut Menu<'_>, placement: &Placement, mode: MultiMode) -> Option<MultiMode> {
    let labels: Vec<&str> = MULTI_MODES.iter().map(|(_, label)| *label).collect();
    let at = MULTI_MODES.iter().position(|(each, _)| *each == mode);
    let id = Id::new(("multi mode", placement.id.0));
    padded(m, |m| m.segments(id, &Segments::new(CHOOSE_BY, &labels, at).full())).map(|chosen| MULTI_MODES[chosen].0).filter(|chosen| *chosen != mode)
}

pub(crate) fn country_picker_config<'a>(id: Id, max_height: f32, multi: bool, loading: bool, error: Option<&'a str>, gone: &'a [String], autofocus: bool, retry: bool) -> crate::components::picker::PickerConfig<'a> {
    crate::components::picker::PickerConfig {
        id,
        search_label: crate::header::FIND_COUNTRY,
        search_placeholder: crate::header::FIND_COUNTRY,
        max_height,
        multi,
        loading,
        error,
        empty_message: NO_COUNTRIES_HERE,
        no_match: crate::components::picker::NO_MATCHING_COUNTRIES,
        gone,
        autofocus_search: autofocus,
        head: None,
        retry,
    }
}

pub const NO_COUNTRIES_HERE: &str = "No Countries At This Date";

fn top_countries(m: &mut Menu<'_>, catalogue: &app_state::layout::Catalogue, placement: &Placement, entry: &ViewEntry, chooser: &CountryChooser<'_>, drawn: Option<&widget_core::ViewDrawn>, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    let resolved = catalogue.resolved(placement);
    match entry.options.iter().find(|option| option.name == views::common::TOP.name) {
        Some(option) => {
            let tip = inherit(catalogue, placement, option).and_then(|inherit| inherit.tip());
            if m.caption_edited(Id::new(("top use default", placement.id.0)), &option.label, tip.as_deref()) {
                acts.push(set(Change::UseDefault(option.name.clone())));
            }
            let current = match (resolved.get(&option.name), &option.kind) {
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
            if let Some(chosen) = padded(m, |m| m.segments(id, &Segments::new(&option.label, &shown, at).full())) {
                let next = counts.get(chosen).copied();
                if next != current {
                    acts.push(set(Change::Option(option.name.clone(), OptionValue::Count(next))));
                }
            }
            if let (Some(chosen), Some(more)) = (current, drawn.and_then(|drawn| drawn.shown).filter(|&more| current.is_some_and(|chosen| more != chosen))) {
                padded(m, |m| m.note(&widget_core::frame::shown_more(chosen, more)));
            }
        }
        None => padded(m, |m| m.note(EVERY_COUNTRY)),
    }
    if let Some(follow) = entry.options.iter().find(|option| option.kind == OptionKind::Country && option.name == views::common::FOLLOW.name) {
        always_show(m, catalogue, placement, follow, chooser, acts, set);
    }
}

fn shows_top(entry: &ViewEntry) -> bool {
    entry.options.iter().any(|option| option.name == views::common::TOP.name)
}

fn always_show(m: &mut Menu<'_>, catalogue: &app_state::layout::Catalogue, placement: &Placement, follow: &OptionEntry, chooser: &CountryChooser<'_>, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    use crate::components::picker;
    let c = m.kit.c;
    let ctx = m.ctx();
    let expanded_key = Id::new(("follow expanded", placement.id.0));
    let mut expanded = ctx.data(|data| data.get_temp::<bool>(expanded_key)).unwrap_or(false);
    let name = |tag: &str| chooser.list.iter().find(|country| country.tag == tag).map_or_else(|| tag.to_owned(), crate::header::Country::title);
    let followed_name = chooser.shown.map(name);
    let resolved = catalogue.resolved(placement);
    let inherited = inherit(catalogue, placement, follow);
    let overridden = inherited.as_ref().is_some_and(|inherit| inherit.overridden);
    let current = resolved.get(&follow.name);
    let fixed = match current {
        Some(OptionValue::Country(Some(tag))) => Some(tag.as_str()),
        _ => None,
    };
    let following = matches!(current, None | Some(OptionValue::Country(None)));
    let (icon, current_label) = match current {
        Some(OptionValue::NoCountry) => (Some(Icon::Minus), NONE.to_owned()),
        _ if following => (Some(Icon::Target), followed_name.clone().unwrap_or_else(|| SELECTED_COUNTRY.to_owned())),
        _ => (None, fixed.map(name).unwrap_or_default()),
    };
    let ids = Id::new(("always show", placement.id.0));
    let tip = inherited.as_ref().and_then(Inherit::tip);
    if m.caption_edited(ids.with("use default"), &follow.label, tip.as_deref()) {
        acts.push(set(Change::UseDefault(follow.name.clone())));
    }
    let unfollowed = following && followed_name.is_none();
    if padded(m, |m| {
        let clicked = m.button_as(ids.with("pick"), Kind::Secondary, Size::Small, icon, &current_label, true).clicked();
        if unfollowed {
            m.note(NO_COUNTRY_SELECTED);
        }
        clicked
    }) {
        expanded = !expanded;
    }
    if expanded {
        let chosen: Vec<&str> = fixed.into_iter().collect();
        let (pending, error) = picker::countries_status(&ctx);
        let default_label = inherited.as_ref().map(|inherit| use_default(&inherit.label));
        let picked = |selected: bool| selected && (inherited.is_none() || overridden);
        let entries: Vec<_> = default_label
            .as_deref()
            .map(|label| picker::PickerEntry { ruled: true, ..picker::pinned_entry(USE_DEFAULT_KEY, label, Icon::Undo, !overridden) })
            .into_iter()
            .chain([picker::unset_entry(SELECTED_COUNTRY, Icon::Target, picked(following)), picker::pinned_entry(NONE_KEY, NONE, Icon::Minus, picked(current == Some(&OptionValue::NoCountry)))])
            .chain(chooser.list.iter().filter_map(|country| picker::country_entry(country, chosen.contains(&country.tag.as_str()))))
            .collect();
        let config = country_picker_config(Id::new(("widget follow picker", placement.id.0)), c.picker_follow_list_max_height, false, pending && chooser.list.is_empty(), error.as_deref(), &[], false, true);
        let action = picker::picker(m, config, &entries);
        if let Some(action) = action.filter(|action| !retried(action, acts)) {
            let next = match action {
                picker::PickerAction::Choose(key) if key == USE_DEFAULT_KEY => Change::UseDefault(follow.name.clone()),
                picker::PickerAction::Choose(key) if key == NONE_KEY => Change::Option(follow.name.clone(), OptionValue::NoCountry),
                action => Change::Option(follow.name.clone(), apply_picker_action(action, false, &chosen, OptionValue::Country, OptionValue::Countries)),
            };
            acts.push(set(next));
            expanded = false;
        }
    }
    ctx.data_mut(|data| data.insert_temp(expanded_key, expanded));
}

pub const SELECTED_COUNTRY: &str = "Selected Country";
pub const NO_COUNTRY_SELECTED: &str = "No Country Selected";
const NONE_KEY: &str = "__none__";
const EVERY_KEY: &str = "__every__";
const USE_DEFAULT_KEY: &str = "__default__";

pub const NONE: &str = "None";

#[expect(clippy::too_many_arguments, reason = "multi-country picker draws mode tabs, chosen chips and inline country list")]
fn multi_countries(m: &mut Menu<'_>, catalogue: &app_state::layout::Catalogue, placement: &Placement, entry: &ViewEntry, option: &OptionEntry, chooser: &CountryChooser<'_>, (max_height, drawn): (f32, Option<&widget_core::ViewDrawn>), acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    use crate::components::picker::{self, ChosenCountry};
    let ctx = m.ctx();
    let mode_key = Id::new(("multi country mode", placement.id.0, option.name.as_str()));
    let adding_key = Id::new(("adding a country", placement.id.0, option.name.as_str()));
    let from_settings = ctx.data_mut(|data| data.remove_temp::<bool>(add_country_key(placement.id))).unwrap_or(false);
    if m.scope.just_opened || from_settings {
        ctx.data_mut(|data| data.insert_temp(adding_key, from_settings));
    }
    let grouped = placement.countries.group().is_some();
    let chosen: Vec<&str> = match placement.options.get(&option.name) {
        Some(OptionValue::Countries(tags)) => tags.iter().map(String::as_str).collect(),
        _ => Vec::new(),
    };
    let opening = if from_settings {
        MultiMode::Choose
    } else if grouped {
        MultiMode::Groups
    } else if chosen.is_empty() && shows_top(entry) {
        MultiMode::Top
    } else {
        MultiMode::Choose
    };
    let mut mode = if m.scope.just_opened || from_settings { opening } else { ctx.data(|data| data.get_temp::<MultiMode>(mode_key)).unwrap_or(opening) };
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
        MultiMode::Top => return top_countries(m, catalogue, placement, entry, chooser, drawn, acts, set),
        MultiMode::Choose => {}
    }
    let adding = ctx.data(|data| data.get_temp::<bool>(adding_key)).unwrap_or(false);
    if chosen.is_empty() && !adding {
        if !shows_top(entry) {
            padded(m, |m| m.note(EVERY_COUNTRY));
        }
        if padded(m, |m| m.button_as(adding_key.with("button"), Kind::Quiet, Size::Small, Some(Icon::Plus), ADD_COUNTRY, true)).clicked() {
            ctx.data_mut(|data| data.insert_temp(adding_key, true));
        }
        return;
    }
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
            let add = padded(m, |m| m.button_as(adding_key.with("button"), Kind::Quiet, Size::Small, Some(Icon::Plus), ADD_COUNTRY, true));
            if add.clicked() {
                ctx.data_mut(|data| data.insert_temp(adding_key, true));
            }
            return;
        }
        m.separator();
    }
    let (pending, error) = picker::countries_status(&ctx);
    let entries: Vec<picker::PickerEntry<'_>> = chooser.list.iter().filter_map(|country| picker::country_entry(country, chosen.contains(&country.tag.as_str()))).collect();
    let gone: Vec<String> = if chooser.list.is_empty() { Vec::new() } else { chosen.iter().filter(|&&tag| !chooser.list.iter().any(|country| country.tag == tag)).map(|tag| (*tag).to_owned()).collect() };
    let config = country_picker_config(Id::new(("widget country picker", placement.id.0, option.name.as_str())), max_height, true, pending && chooser.list.is_empty(), error.as_deref(), &gone, true, true);
    let action = picker::picker(m, config, &entries);
    if let Some(action) = action.filter(|action| !retried(action, acts)) {
        if grouped {
            acts.push(set(Change::Countries(Countries::Follow)));
        }
        let next = apply_picker_action(action, true, &chosen, OptionValue::Country, OptionValue::Countries);
        acts.push(set(Change::Option(option.name.clone(), next)));
    }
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
        let picked = m.boxed(taffy::Style { padding: build::pad(m.kit.menu.pad_x, m.kit.menu.pad_y), ..build::row(m.kit.menu.gap) }, |m| {
            m.label(MEMBERS, c.group_font, c.group_ink, false);
            m.segments(id, &Segments::new(MEMBERS, &labels, Some(usize::from(ever))).tips(&tips))
        });
        if let Some(at) = picked {
            let counts_ever = tabs[at].0;
            if counts_ever != ever {
                acts.push(set(Change::Countries(grouped(counts_ever, group.clone()))));
            }
        }
    }
    match held {
        Some(Err(why)) => {
            let shown = chrome_controls::status::failure(GROUPS_UNAVAILABLE, "", why);
            let press = m.status(Id::new(("groups unavailable", placement.id.0)), &shown);
            acts.extend(kit_ui::status_act(press, &shown, || None));
        }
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
    let entries: Vec<picker::PickerEntry<'_>> = chooser.list.iter().filter_map(|country| picker::country_entry(country, country.tag == *tag)).collect();
    let config = country_picker_config(Id::new(("widget war picker", placement.id.0)), max_height, false, pending && chooser.list.is_empty(), error.as_deref(), &[], false, error.is_some());
    let action = picker::picker(m, config, &entries);
    if let Some(action) = action.filter(|action| !retried(action, acts))
        && let picker::PickerAction::Choose(chosen) = action
        && chosen != *tag
    {
        acts.push(set(Change::Countries(grouped(ever, Group::War(chosen)))));
    }
}

fn countries(m: &mut Menu<'_>, catalogue: &app_state::layout::Catalogue, placement: &Placement, entry: &ViewEntry, chooser: &CountryChooser<'_>, drawn: Option<&widget_core::ViewDrawn>, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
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
            OptionKind::Countries => multi_countries(m, catalogue, placement, entry, option, chooser, (per_height, drawn), acts, set),
            OptionKind::Country => {
                let chosen: Vec<&str> = match placement.options.get(&option.name) {
                    Some(OptionValue::Country(Some(tag))) => vec![tag.as_str()],
                    _ => Vec::new(),
                };
                let every = crate::catalogue::accepts_every_country(&placement.view, &option.name);
                let all = every && placement.options.get(&option.name) == Some(&OptionValue::NoCountry);
                let unset = if option.name == app_state::layout::COUNTRY_OPTION { FOLLOW_HEADER } else { CLEAR_COUNTRY };
                let (pending, error) = picker::countries_status(&ctx);
                let mut entries = Vec::with_capacity(chooser.list.len() + 1 + usize::from(every));
                entries.push(picker::unset_entry(unset, if every { Icon::Target } else { Icon::Globe }, chosen.is_empty() && !all));
                if every {
                    entries.push(picker::pinned_entry(EVERY_KEY, crate::arrange::EVERY_COUNTRY, Icon::Globe, all));
                }
                for country in chooser.list {
                    entries.extend(picker::country_entry(country, chosen.contains(&country.tag.as_str())));
                }
                let gone: Vec<String> = if chooser.list.is_empty() { Vec::new() } else { chosen.iter().filter(|&&tag| !chooser.list.iter().any(|country| country.tag == tag)).map(|tag| (*tag).to_owned()).collect() };
                let mut config = country_picker_config(Id::new(("widget country picker", placement.id.0, option.name.as_str())), per_height, false, pending && chooser.list.is_empty(), error.as_deref(), &gone, index == 0, error.is_some());
                config.search_placeholder = crate::header::FIND_A_COUNTRY;
                let action = picker::picker(m, config, &entries);
                if let Some(action) = action.filter(|action| !retried(action, acts)) {
                    let next = match action {
                        picker::PickerAction::Choose(key) if key == EVERY_KEY => OptionValue::NoCountry,
                        action => apply_picker_action(action, false, &chosen, OptionValue::Country, OptionValue::Countries),
                    };
                    acts.push(set(Change::Option(option.name.clone(), next)));
                    m.scope.close();
                }
            }
            OptionKind::Row { unset } | OptionKind::Rows { unset } => {
                let Some((_, choices)) = crate::catalogue::choices(&placement.view, &option.name) else { continue };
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
                let gone: Vec<String> = if listed_rows.is_empty() { Vec::new() } else { chosen.iter().filter(|&&key| !listed_rows.iter().any(|row| row.key == key)).map(|key| (*key).to_owned()).collect() };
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
                        no_match: crate::components::picker::NO_MATCHING_CHOICES,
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
    use crate::components::calendar::{self, CalendarBounds, End, Picked, validate_hour};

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
    let times = entry.times_for(&placement.options);
    time_menu(m, current_kind, &times, has_campaign, window, &mut chosen_kind, &mut chosen_window);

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
                        Err(err) => refused = Some(err.reason()),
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

    if let Some(reason) = &refused {
        m.status(Id::new(("time refused", placement.id.0)), &kit_ui::Status::failed(CANT_PIN_NOW).reason(reason));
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
                _ => app_base::chrome_host::PINNED_OUTSIDE.to_owned(),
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
                    Err(err) => refused = Some(err.reason()),
                }
            }
        }
        TimeMode::Range { from, to } if times.contains(&TimeKind::Range) => {
            if let Some(b) = &bounds {
                let calendar_id = Id::new(("time range", placement.id.0));
                let open = calendar::is_open(&ctx, calendar_id);
                let gap = m.kit.space(scene_style::SpaceRole::Md);
                padded(m, |m| {
                    m.boxed(build::row(gap), |m| {
                        for (end, name, hour) in [(End::From, calendar::FROM, from), (End::To, calendar::TO, to)] {
                            let anchor = calendar_id.with(name);
                            m.boxed(build::grow(build::column(c.menu_item_gap)), |m| {
                                m.text(name, TypeRole::Label, c.overlay_quiet_ink);
                                if calendar::trigger(m, anchor, name, &widget_core::date::format_date_time(hour), None, open).clicked() {
                                    calendar::open_range(&ctx, calendar_id, anchor, from, to, end, b);
                                }
                            });
                        }
                    });
                });
                if let Some(Picked::Range(next_from, next_to)) = calendar::calendar_in(m, calendar_id, b, sample_hour, calendar::APPLY)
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
        let response = if reason.is_none() { kit_ui::on_hover_tooltip(response, &m.kit, tooltip, false) } else { response };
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
            entry.options.iter().filter(|option| in_settings(&view, option) && !in_chart(&view, option)).map(|option| option.name.as_str()).collect::<Vec<_>>()
        };
        assert_eq!(held("army-size"), ["countFor", "byType"], "the measure sits by the title; countries, Top and Always Show sit in the countries chip");
        assert_eq!(held("factories"), ["types", "split"]);
        assert_eq!(held("air-force-size"), ["ownership", "split"]);
        assert_eq!(held("territory"), ["rule"]);
        for entry in &built.views {
            let placement = built.placement(&entry.view, app_state::layout::PlacementId(1), None).unwrap();
            for option in entry.options.iter().filter(|option| matches!(option.name.as_str(), views::lanes::ORDER | widget_models::heat::MATRIX_ORDER)) {
                assert!(in_settings(&entry.view, option), "the {} control belongs in widget settings", option.label);
                assert!(!super::country_options(entry, &placement).any(|other| other == option), "ordering rows must not repeat the picker in the countries chip");
            }
        }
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
    fn the_time_reading_opens_only_when_keys_move_into_a_widget_and_goes_with_the_pointer() {
        use app_state::input::Surface;
        let ctx = egui::Context::default();
        let widget = PlacementId(3);
        let into = Surface::Widget(widget);
        let mut time = 0.0;
        let mut step = |seconds: f64, events: Vec<egui::Event>, focus: Option<Surface>, arrive: bool| {
            time += seconds;
            kit_ui::note_input(&ctx, &events);
            let mut shown = None;
            let mut out = ctx.run_ui(egui::RawInput { time: Some(time), events, ..Default::default() }, |ui| {
                if arrive {
                    keys_arrived(ui.ctx(), into);
                }
                shown = focus.and_then(|focus| keyed_reading(ui.ctx(), 5_000, focus));
            });
            out.textures_delta.clear();
            shown
        };
        let (chrome, held) = (Some(Surface::Chrome), Some(into));
        assert_eq!(step(0.0, vec![key(egui::Key::Tab)], chrome, true), None, "Tab moves the keys into the widget, which holds them from the next frame");
        assert_eq!(step(0.1, Vec::new(), held, false), Some(widget), "the reading opens once the widget holds the keys");
        assert_eq!(step(1.0, Vec::new(), held, false), Some(widget));
        assert_eq!(step(0.1, vec![egui::Event::PointerMoved(egui::pos2(40.0, 40.0))], held, false), None, "moving the pointer dismisses it");
        assert_eq!(step(0.1, Vec::new(), held, false), None, "and it stays dismissed");
        assert_eq!(step(0.1, vec![key(egui::Key::Escape)], held, false), None, "Expand, Restore and Escape hand the widget the keys without moving them into it, so nothing opens");

        step(1.0, vec![key(egui::Key::Tab)], chrome, true);
        assert_eq!(step(0.1, Vec::new(), held, false), Some(widget));
        assert_eq!(step(5.0, Vec::new(), held, false), None, "it closes after its time");

        step(1.0, vec![key(egui::Key::Tab)], chrome, true);
        assert_eq!(step(0.1, Vec::new(), held, false), Some(widget));
        assert_eq!(step(0.1, Vec::new(), chrome, false), None);
        assert_eq!(step(0.1, Vec::new(), held, false), None, "once the keys leave, coming back by Escape opens nothing");

        step(1.0, vec![key(egui::Key::Tab)], chrome, true);
        assert_eq!(step(0.1, Vec::new(), held, false), Some(widget));
        step(0.1, Vec::new(), None, false);
        assert_eq!(step(0.1, Vec::new(), held, false), None, "a frame without the reading, as when a menu or Expand comes between, ends it");
    }

    #[test]
    fn feed_filters_expand_by_group_and_change_in_place_from_the_keyboard() {
        check_group("event-feed", "Events", "Air Ace Events", "World News", Some("War Declared"));
    }

    #[test]
    fn the_scoreboard_keeps_rank_by_outside_the_keyboard_operable_measures_group() {
        let entry = &native_wars::scoreboard_table::TABLE;
        let off = entry.options.iter().find(|option| matches!(option.kind, views::OptionKind::Toggle { default: false })).unwrap();
        let on = entry.options.iter().find(|option| matches!(option.kind, views::OptionKind::Toggle { default: true })).unwrap();
        check_group(entry.kind, "Measures", off.label, on.label, None);
    }

    fn check_group(kind: &str, group: &str, off: &str, on: &str, other: Option<&str>) {
        let app = crate::chrome::tests::listed_app(&[], &[]);
        let placement = app.pages().catalogue().placement(&ViewRef { kind: kind.into(), view: "default".into() }, PlacementId(1), None).unwrap();
        let entry = app.pages().catalogue().view(&placement.view).unwrap();
        let option = entry.options.iter().find(|option| option.label == off).unwrap();
        let chooser = CountryChooser { list: &[], rows: None, shown: None, name: &|_, _| None };
        let spot = Spot {
            placement: placement.id,
            title: entry.title.clone(),
            rect: egui::Rect::from_min_size(egui::pos2(20.0, 140.0), egui::vec2(500.0, 450.0)),
            controls: SpotControls::default(),
            drilled: None,
            held: Vec::new(),
            drawn_view: None,
            sibling: None,
            table: None,
        };
        let (styled, ctx) = kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let frame = |events| {
            let mut acts = Vec::new();
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 550.0))), events, ..Default::default() };
            let mut output = ctx.run_ui(input, |_| widget_popover(&ctx, &kit, &app, &spot, &placement, Popover::Settings, &chooser, &mut acts));
            output.textures_delta.clear();
            let tree = output.platform_output.accesskit_update.unwrap();
            let labels: Vec<_> = tree.nodes.iter().filter_map(|(_, node)| node.label().map(str::to_owned)).collect();
            (acts, labels)
        };
        frame(Vec::new());
        let (_, labels) = frame(Vec::new());
        assert!(labels.iter().any(|label| label == group) && !labels.iter().any(|label| label == off), "{kind} opens on groups");
        if kind == native_wars::scoreboard_table::TABLE.kind {
            assert!(labels.iter().any(|label| label == native_wars::scoreboard_table::RANK_BY.label));
        }
        let disclosure = Id::new(("option group", placement.id.0, group));
        let top = || {
            let menu = crate::menu::sheets(&ctx).pop().unwrap();
            let row = menu.laid.shown(disclosure).expect("the group stays visible");
            menu.origin.1 + row.y0
        };
        let before = top();
        ctx.memory_mut(|memory| memory.request_focus(disclosure));
        frame(vec![key(egui::Key::Enter)]);
        frame(Vec::new());
        let (_, labels) = frame(Vec::new());
        assert_eq!(top(), before, "opening {group} must keep its row under the pointer");
        assert!(labels.iter().any(|label| label == off) && !labels.iter().any(|label| Some(label.as_str()) == other), "only the chosen group opens");
        ctx.memory_mut(|memory| memory.request_focus(Id::new(("group toggle", placement.id.0, option.name.as_str()))));
        let (acts, _) = frame(vec![key(egui::Key::Enter)]);
        assert_eq!(acts, [frames(FramesEvent::Set(placement.id, Change::Option(option.name.clone(), OptionValue::Toggle(true))))]);
        assert!(frame(Vec::new()).1.iter().any(|label| label == on), "another option can be changed immediately");
    }

    #[test]
    fn choosing_a_tables_columns_opens_its_settings_scrolled_to_columns() {
        let app = crate::chrome::tests::listed_app(&[], &[]);
        let board = &native_wars::scoreboard_table::TABLE;
        let placement = app.pages().catalogue().placement(&ViewRef { kind: board.kind.into(), view: "default".into() }, PlacementId(1), None).unwrap();
        let mut t = widget_models::table::TableBuilder::new(1);
        t.text("name", "Country");
        for i in 0..12 {
            t.figure(&format!("c{i}"), &format!("Column {i}"), widget_core::Format::Integer);
        }
        let model = t.build().unwrap().into_model();
        let chooser = CountryChooser { list: &[], rows: None, shown: None, name: &|_, _| None };
        let spot = Spot {
            placement: placement.id,
            title: board.title.to_owned(),
            rect: egui::Rect::from_min_size(egui::pos2(20.0, 20.0), egui::vec2(500.0, 250.0)),
            controls: SpotControls::default(),
            drilled: None,
            held: Vec::new(),
            drawn_view: None,
            table: Some(widget_models::table::Menu::from_saved(&model, widget_models::table::Saved::default())),
            sibling: None,
        };
        let (styled, ctx) = kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let scroll = Id::new(("widget popover", placement.id.0, Popover::Settings as u8)).with("menu scroll");
        let frame = || {
            let mut acts = Vec::new();
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 360.0))), ..Default::default() };
            let mut output = ctx.run_ui(input, |_| widget_popover(&ctx, &kit, &app, &spot, &placement, Popover::Settings, &chooser, &mut acts));
            output.textures_delta.clear();
            crate::menu::build::offset_of(&ctx, scroll)
        };
        frame();
        assert_eq!(frame(), 0.0, "the gear opens Widget Settings at its top");
        crate::table_choices::reveal_columns(&ctx, placement.id);
        frame();
        let at = frame();
        assert!(at > 0.0, "choosing columns scrolls the settings down to Columns");
        assert_eq!(open_group(&ctx, placement.id), Some(option_group_id(placement.id, crate::table_menu::COLUMNS)), "and opens the Columns group");
        assert!(!crate::table_choices::revealing(&ctx, placement.id), "and does so once");
        assert_eq!(frame(), at, "after which the reader scrolls it");
    }

    #[test]
    fn the_page_menu_holds_moves_at_the_ends_and_delete_on_the_only_page_with_its_reason() {
        let held = |index: usize, count: usize| page_menu(index, count, "Delete?", false).into_iter().filter(|(_, item)| item.disabled).map(|(action, item)| (action, item.hint)).collect::<Vec<_>>();
        assert_eq!(held(0, 3), [(PageAction::MoveUp, None)], "the first page cannot move up");
        assert_eq!(held(2, 3), [(PageAction::MoveDown, None)], "the last page cannot move down");
        assert_eq!(held(1, 3), [], "a middle page holds nothing");
        assert_eq!(held(0, 1), [(PageAction::MoveUp, None), (PageAction::MoveDown, None), (PageAction::Delete, Some(KEEP_ONE_PAGE))], "the only page keeps Delete held with its reason for the hover");
        let clean = page_menu(0, 3, "", false);
        assert_eq!(clean[0].1.key, Some(app_state::keys::RENAME_KEY), "Rename shows its key");
        assert!(clean.iter().all(|(action, _)| *action != PageAction::Reset));
        assert!(page_menu(0, 3, "", true).iter().any(|(action, item)| *action == PageAction::Reset && item.confirm.is_some()), "changed pages offer Reset with confirmation");
    }

    #[test]
    fn the_view_menu_ticks_every_stacked_view_and_lists_them_first_top_to_bottom() {
        use app_state::layout::Stacked;
        let catalogue = crate::catalogue::build();
        let view = app_state::layout::ViewRef { kind: "faction-strength".into(), view: "lines".into() };
        let mut placement = catalogue.placement(&view, PlacementId(1), None).expect("lines are catalogued");
        let views = own_views(&view.kind);
        let listed = |placement: &Placement| view_rows(&views, placement, None).into_iter().map(|row| (row.view.view.to_string(), row.item.checked, row.item.disabled)).collect::<Vec<_>>();
        let single = listed(&placement);
        assert!(single.iter().any(|(id, checked, held)| id == "lines" && *checked && !*held), "the one view shown is ticked and drawn as plainly as any other, never greyed as if unavailable: {single:?}");
        assert_eq!(app_base::stack::toggled(&placement, "lines"), placement.stacked(), "and clicking it leaves it shown, so a widget always shows a view");
        assert!(single.iter().any(|(id, checked, held)| id == "race" && !*checked && !*held), "another view can be ticked to stack it: {single:?}");
        placement.stack = vec![Stacked { view: "lines".into(), weight: 1000 }, Stacked { view: "race".into(), weight: 1000 }];
        let stacked = listed(&placement);
        assert_eq!(stacked[..2].iter().map(|(id, checked, held)| (id.as_str(), *checked, *held)).collect::<Vec<_>>(), [("lines", true, false), ("race", true, false)], "stacked views lead the menu in their order, top first, each ticked and free to untick");
        placement.stack.reverse();
        assert_eq!(listed(&placement)[0].0, "race", "reordering the stack reorders the menu");
    }

    #[test]
    fn the_view_menu_ticks_the_form_drawn_and_holds_a_form_that_cannot_be_drawn_without_a_reason() {
        let view = app_state::layout::ViewRef { kind: "political-power-spending-breakdown".into(), view: "ring".into() };
        let placement = crate::catalogue::build().placement(&view, PlacementId(1), None).expect("the ring is catalogued");
        let views = own_views(&view.kind);
        let rows = |drawn: Option<&widget_core::ViewDrawn>| view_rows(&views, &placement, drawn).into_iter().map(|row| (row.view.view.to_string(), row.item.checked, row.item.disabled, row.item.hint.is_some())).collect::<Vec<_>>();
        fn state(rows: &[(String, bool, bool, bool)], id: &str) -> (bool, bool) {
            rows.iter().find(|(v, ..)| v == id).map(|(_, checked, held, hinted)| {
                assert!(!hinted, "{id} carries no hint");
                (*checked, *held)
            }).unwrap_or_else(|| panic!("{id} is offered: {rows:?}"))
        }
        let saved = rows(None);
        assert_eq!((state(&saved, "ring"), state(&saved, "parts")), ((true, false), (false, false)), "with nothing said of the drawing, the saved choice is ticked, and drawn plainly although it is the one view a widget cannot be left without");
        let why = "Too many small parts to show as a ring at this size.";
        let fell = widget_core::ViewDrawn { view: Some("parts"), refused: vec![("ring", why)], shown: None };
        let fell = rows(Some(&fell));
        assert_eq!(state(&fell, "parts"), (true, false), "the form drawn is ticked");
        let stacked = Placement { stack: vec![app_state::layout::Stacked { view: "ring".into(), weight: 1000 }, app_state::layout::Stacked { view: "parts".into(), weight: 1000 }], ..placement.clone() };
        let shown = widget_core::ViewDrawn { view: Some("parts"), refused: vec![("ring", why)], shown: None };
        let shown = view_rows(&views, &stacked, Some(&shown)).into_iter().find(|row| row.view.view == "ring").map(|row| (row.item.checked, row.item.disabled));
        assert_eq!(shown, Some((true, false)), "a stacked form that falls back at this size can still be unticked, never left ticked and held");
        assert_eq!(state(&fell, "ring"), (false, true), "the saved form that cannot be drawn is held, with no reason on hover or for a screen reader");
        assert_eq!(state(&fell, "mosaic"), (false, false), "a form that can be drawn stays offered");
        assert_eq!(placement.view, view, "the saved choice is kept, so the ring comes back when its parts allow");
    }

    #[test]
    fn the_speed_menu_types_a_custom_speed_in_place_and_applies_it_only_inside_its_range() {
        let (styled, ctx) = kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0));
        let id = Id::new("speed menu under test");
        let field = id.with("custom");
        let current = Speed::all().nth(1).expect("a preset speed");
        let frame = |events: Vec<egui::Event>| {
            let mut acts = Vec::new();
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                let anchor = AnchorRect::of(egui::Rect::from_min_size(egui::pos2(200.0, 10.0), egui::vec2(60.0, 20.0)));
                speed_popover(ui.ctx(), &kit, current, app_state::speeds::Surface::Pages.speed_name(), id, anchor, PopoverAlign::Centre, &mut acts);
            });
            out.textures_delta.clear();
            (acts, out.platform_output.accesskit_update)
        };
        let speeds = |acts: &[Act]| acts.iter().filter(|act| matches!(act, Act::App(event) if matches!(event.as_ref(), AppEvent::Playback(PlaybackEvent::Speed(_))))).count();
        kit_ui::popover_open(&ctx, id, None);
        frame(Vec::new());
        let (_, update) = frame(Vec::new());
        let update = update.expect("accesskit update");
        let labels: Vec<&str> = update.nodes.iter().filter_map(|(_, node)| node.label()).collect();
        assert!(labels.contains(&CUSTOM_SPEED_FIELD), "the custom field sits in the menu: {labels:?}");
        assert!(!labels.contains(&"Custom…") && !labels.contains(&"Apply"), "with no Custom… row and no Apply button: {labels:?}");
        ctx.memory_mut(|memory| memory.request_focus(field));
        frame(vec![egui::Event::Text("2000".to_owned())]);
        let (acts, update) = frame(vec![key(egui::Key::Enter)]);
        assert_eq!(speeds(&acts), 0, "2000 is out of range, so Enter applies nothing");
        assert!(kit_ui::popover_is_open(&ctx, id), "and the menu stays open");
        let why = Speed::custom(2000.0).expect_err("out of range");
        let described = update.expect("accesskit update").nodes.iter().any(|(_, node)| node.label() == Some(CUSTOM_SPEED_FIELD) && node.description() == Some(why.as_str()));
        assert!(described, "the field carries Speed::custom's refusal as its description");
        ctx.memory_mut(|memory| memory.request_focus(field));
        frame(Vec::new());
        let (acts, _) = frame(vec![key(egui::Key::Escape)]);
        frame(Vec::new());
        assert!(speeds(&acts) == 0 && !kit_ui::popover_is_open(&ctx, id), "Escape closes without applying");
        kit_ui::popover_open(&ctx, id, None);
        frame(Vec::new());
        frame(Vec::new());
        ctx.memory_mut(|memory| memory.request_focus(field));
        frame(vec![egui::Event::Text("12".to_owned())]);
        let (acts, _) = frame(vec![key(egui::Key::Enter)]);
        frame(Vec::new());
        assert_eq!(acts, [Act::app(AppEvent::Playback(PlaybackEvent::Speed(Speed::custom(12.0).expect("in range"))))], "12 and Enter apply 12 h/s");
        assert!(!kit_ui::popover_is_open(&ctx, id), "and close the menu");
        assert_eq!(custom_text(Speed::custom(2.5).expect("in range")), "2.5", "the field opens on a custom speed in use");
        assert_eq!(custom_text(current), "", "and empty on a preset, showing its placeholder");
        let level = Speed::custom(100.0 / 19.0).expect("a map level's speed");
        assert_eq!(format!("{} {SPEED_UNIT}", custom_text(level)), level.label(), "the field shows a custom speed as the chip does");
        assert_eq!(custom_speed(&custom_text(level), level), Some(level), "so Enter on the untouched field keeps the exact speed");
        assert_eq!(custom_speed("5.5", level), Speed::custom(5.5).ok(), "and a typed speed still applies");
    }

    #[test]
    fn a_held_control_shows_no_reason_beside_it_on_hover_or_to_a_screen_reader() {
        let (styled, ctx) = kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0));
        let why = "Held For This Test";
        let labels = |frames: usize| {
            let mut update = None;
            for _ in 0..frames {
                let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                    let anchor = AnchorRect::of(egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(10.0, 10.0)));
                    crate::menu::popover(ui.ctx(), &kit, PopoverConfig::new(Id::new("held controls under test"), anchor, "Held"), |m| {
                        toggle_option(m, "Count Refits", true, None, Some(why), None);
                        choice_option(m, "Count", &[("ic", "IC"), ("units", "Units")], "ic", None, &[Some(why), Some(why)], None);
                        m.item(&MenuItem::new("Delete Page").disabled(true));
                    });
                });
                out.textures_delta.clear();
                update = out.platform_output.accesskit_update;
            }
            let update = update.expect("accesskit update");
            let labels: Vec<String> = update.nodes.iter().flat_map(|(_, node)| [node.label(), node.value()]).flatten().map(str::to_owned).collect();
            let described = update.nodes.iter().any(|(_, node)| node.description() == Some(why));
            (labels, described)
        };
        let (labels, described) = labels(3);
        assert!(["Count Refits", "IC", "Units", "Delete Page"].iter().all(|shown| labels.iter().any(|label| label == shown)), "the held controls are laid out: {labels:?}");
        assert!(!labels.iter().any(|label| label.contains(why)), "no reason text sits under or beside a held control: {labels:?}");
        assert!(!described, "a held widget setting says no reason, on hover or to a screen reader");
    }

    #[test]
    fn the_rename_dialog_takes_typing_saves_on_enter_and_steps_back_on_escape() {
        let (styled, ctx) = kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0));
        let frame = |label: &str, events: Vec<egui::Event>| {
            let mut acts = Vec::new();
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| rename_page_modal(ui.ctx(), &kit, label, &mut acts));
            out.textures_delta.clear();
            acts
        };
        for _ in 0..3 {
            assert!(frame("Overview", Vec::new()).is_empty(), "opening asks nothing of the pages");
        }
        assert!(ctx.memory(|memory| memory.focused()) == Some(Id::new("page name")), "the name field takes the keyboard when the dialog opens");
        let typed = frame("Overview", vec![egui::Event::Text("s".to_owned())]);
        assert!(["Overviews", "sOverview"].iter().any(|name| typed == [pages(PagesEvent::Name((*name).to_owned()))]), "typing renames as it goes: {typed:?}");
        let saved = frame("Overviews", vec![key(egui::Key::Enter)]);
        assert!(saved.contains(&pages(PagesEvent::Confirm)), "Enter saves: {saved:?}");
        frame("Overviews", Vec::new());
        let left = frame("Overviews", vec![key(egui::Key::Escape)]);
        assert_eq!(left, [pages(PagesEvent::Back)], "Escape steps back once, even from the field");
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
            drilled: None,
            held: Vec::new(),
            drawn_view: None,
            sibling: None,
            controls: SpotControls {
                grip: None,
                menu: Some(menu),
                country: Some(country),
                time: Some(time),
                view_menu: Some(view),
                measure: Some(measure),
                expand: Some(egui::Rect::from_min_size(egui::pos2(426.0, 105.0), Vec2::splat(28.0))),
                icon: None,
                country_label: None,
                country_shown: None,
                view_shown: None,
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
        let catalogue = crate::catalogue::build();
        let placement = catalogue.placement(&view, PlacementId(1), None).expect("the factories race is catalogued");
        let entry = catalogue.view(&view).expect("the factories race has an entry");
        assert!(super::folded(&spot, &placement, entry).is_empty(), "with every chip in the header the gear offers none of them");
        let narrow = Spot { controls: SpotControls { measure: None, view_menu: None, ..spot.controls.clone() }, ..spot.clone() };
        assert_eq!(super::folded(&narrow, &placement, entry), [Popover::Measure, Popover::View], "a chip the header folded away is offered in the gear, measure first");
        assert_eq!(control_anchor(c, &narrow, Popover::Measure, 38.0).rect, menu, "and its menu opens from the gear");
        let unseen = Spot { controls: SpotControls::default(), ..spot.clone() };
        assert!(super::folded(&unseen, &placement, entry).is_empty(), "a header not drawn yet folds nothing");
        let flagless = Spot { controls: SpotControls { country: None, ..spot.controls.clone() }, ..spot.clone() };
        assert_eq!(super::folded(&flagless, &placement, entry), [Popover::Countries], "a country chip the header folded away is offered in the gear");

        use widget_core::Expand;
        assert_eq!(super::folded_expand(&spot, None, false), None, "with Expand in the header the gear does not offer it");
        let tiny = Spot { controls: SpotControls { expand: None, time: None, view_menu: None, ..spot.controls.clone() }, ..spot };
        assert_eq!(super::folded_expand(&tiny, None, false), Some(Expand::Expand), "a header too narrow for it folds Expand into the gear");
        assert_eq!(super::folded_expand(&tiny, Some(PlacementId(1)), false), Some(Expand::Restore), "and Restore while this widget is expanded");
        assert_eq!(super::folded_expand(&tiny, Some(PlacementId(2)), false), Some(Expand::Expand), "another widget's expansion is not this one's");
        assert_eq!(super::folded_expand(&tiny, None, true), None, "edit mode offers no Expand");
        assert_eq!(super::folded_expand(&unseen, None, false), None, "a header not drawn yet folds nothing");
    }

    #[test]
    fn the_widget_icon_menu_offers_only_what_it_can_do_and_no_disabled_custom_icon_entries() {
        use crate::icon_style::{CHANGE_COLOUR, CHANGE_ICON, RESET_ICON, UPLOAD_IMAGE};
        let settings = app_state::settings::Settings::default();
        let target = crate::icon_style::Target::Widget("bars".into());
        let labels = |can_remove, settings: &app_state::settings::Settings| super::icon_menu_entries(can_remove, crate::icon_style::entries(settings, &target)).into_iter().map(|(_, item)| (item.label, item.disabled)).collect::<Vec<_>>();
        let styling = [(CHANGE_ICON, false), (UPLOAD_IMAGE, false), (CHANGE_COLOUR, false)];
        assert_eq!(labels(false, &settings), [[(crate::shell::WIDGET_SETTINGS, false)].as_slice(), &styling].concat());
        assert_eq!(labels(true, &settings), [[(crate::shell::WIDGET_SETTINGS, false)].as_slice(), &styling, &[(REMOVE, false)]].concat(), "Remove only while editing the page");
        let styled = target.with(&settings, |style| style.colour = Some("#336699".into()));
        assert_eq!(labels(false, &styled).last(), Some(&(RESET_ICON, false)), "Reset appears once the kind is styled");
    }
}

fn campaign_field(m: &mut Menu<'_>, app: &App, placement: &Placement, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    let c = m.kit.c;
    let id = placement.id;
    let label = campaign_label(app, placement.reads);
    let menu_id = Id::new(("campaign menu", id.0));
    let ctx = m.ctx();
    let open = kit_ui::popover_is_open(&ctx, menu_id);
    let button = m.setting_row(CAMPAIGN, Height::Row, |m| m.select_trigger(menu_id.with("button"), &campaign_control(&label), &label, None, open));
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
        if s.item(&MenuItem::new(THIS_CAMPAIGN).icon(Icon::Star).hint(&hint).checked(shown)).clicked() {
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

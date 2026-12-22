use app_state::app::{AppEvent, Location, Section};
use app_state::pages::{PagesEvent, Shift};
use app_state::playback::{PlaybackEvent, Step};
use app_state::session::CampaignEvent;
use egui::accesskit::{Action, Role};
use scene_marks::Rect;

use super::layout::{Kind, Laid, Slot, rail};
use super::line::{self, View};
use super::paint::Geometry;
use super::{Ctl, Enter, Frame, LibLine, Look, Model, Tool};
use crate::chrome::{Act, Shown, WindowAsk};
use crate::components::{self as kit_ui, AnchorRect, Kit};

pub const SHOW_SIDEBAR: &str = "Show Sidebar";
pub const OPEN_SIDEBAR: &str = "Open Sidebar";
pub const CLOSE_SIDEBAR: &str = "Close Sidebar";
pub const ZOOM_IN: &str = "Zoom In";
pub const ZOOM_OUT: &str = "Zoom Out";
pub const MINIMISE: &str = "Minimise";
pub const MAXIMISE: &str = "Maximise";
pub const RESTORE: &str = "Restore Down";
pub const CLOSE_WINDOW: &str = "Close";
pub const MAP_TOOLS: &str = "Map Tools";
pub const TOP_BAR: &str = "Top Bar";
pub const SHOW_PLAYHEAD: &str = "Go To Date";
pub const SWITCH_CAMPAIGN: &str = "Recording Details";
pub const SPEED: &str = "Playback Speed";
pub const SPEED_LEVELS: &str = "Speed";
pub const EXPORT_PAGE: &str = "Export Page";
pub const EXPORT_MAP: &str = "Export Map";
pub const SAVE_OPTIONS: &str = "Save Options";
pub const MORE_TOOLS: &str = "More Map Tools";
pub const SHOW_EXPORT: &str = "Show The Export";
pub const FULL_SCREEN: &str = "Full Screen";
pub const EXPORT_MAP_DIALOG: &str = "Export Map…";
pub const EXIT_FULL_SCREEN: &str = "Exit Full Screen";

pub fn egui_rect(r: Rect) -> egui::Rect {
    egui::Rect::from_min_max(egui::pos2(r.x0, r.y0), egui::pos2(r.x1, r.y1))
}

pub fn id_of(ctl: Ctl) -> egui::Id {
    match ctl {
        Ctl::Aircraft => crate::details::aircraft::trigger_id(),
        _ => egui::Id::new(("frame control", ctl)),
    }
}

pub fn done_menu_id() -> egui::Id {
    egui::Id::new("frame done menu")
}

pub fn more_id() -> egui::Id {
    egui::Id::new("frame more map tools")
}

fn gear_anchor_id() -> egui::Id {
    egui::Id::new("frame map settings anchor")
}

pub fn recording_details_id() -> egui::Id {
    egui::Id::new("frame recording details")
}

pub fn notices_id() -> egui::Id {
    egui::Id::new("frame notices")
}

pub fn history_id() -> egui::Id {
    egui::Id::new("frame campaign history")
}

pub fn speed_id() -> egui::Id {
    egui::Id::new("transport speed popover")
}

fn page_menu_id() -> egui::Id {
    egui::Id::new("sidebar page menu")
}

fn over_id() -> egui::Id {
    egui::Id::new("sidebar over the page")
}

pub fn sidebar_over(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(over_id())).unwrap_or(false)
}

pub(crate) fn toggle_sidebar_overlay(ctx: &egui::Context) {
    if sidebar_over(ctx) {
        crate::chrome::dismiss_archive(ctx);
    } else {
        set_sidebar_over(ctx, true);
    }
}

pub fn set_sidebar_over(ctx: &egui::Context, open: bool) {
    if sidebar_over(ctx) == open {
        return;
    }
    ctx.data_mut(|data| {
        data.insert_temp(over_id(), open);
        data.insert_temp(over_id().with("focus"), true);
    });
}

fn analytics_open_id() -> egui::Id {
    egui::Id::new("sidebar analytics open")
}

pub fn analytics_open(ctx: &egui::Context) -> bool {
    ctx.data_mut(|data| *data.get_persisted_mut_or(analytics_open_id(), true))
}

fn rail_drag_id() -> egui::Id {
    egui::Id::new("sidebar rail width")
}

pub fn dragged_width(ctx: &egui::Context) -> Option<f32> {
    ctx.data(|data| data.get_temp::<f32>(rail_drag_id()))
}

struct Named {
    label: String,
    role: Role,
    value: Option<String>,
    expanded: Option<bool>,
    selected: Option<bool>,
    description: Option<String>,
    numeric: Option<(f64, f64, f64)>,
}

impl Named {
    fn button(label: impl Into<String>) -> Named {
        Named { label: label.into(), role: Role::Button, value: None, expanded: None, selected: None, description: None, numeric: None }
    }

    fn with(mut self, f: impl FnOnce(&mut Named)) -> Named {
        f(&mut self);
        self
    }
}

fn collapse_name(model: &Model, laid: &Laid) -> &'static str {
    let over = model.side.as_ref().is_some_and(|side| side.float == super::Float::Over);
    match (model.narrow, over, model.bar.sidebar_shown, laid.peeking) {
        (_, true, ..) => CLOSE_SIDEBAR,
        (true, false, ..) => OPEN_SIDEBAR,
        (false, _, true, _) => crate::chrome::HIDE_SIDEBAR,
        (false, _, false, true) => crate::chrome::KEEP_SIDEBAR,
        (false, _, false, false) => SHOW_SIDEBAR,
    }
}

fn page_description(page: &super::PageRow) -> String {
    let count = if page.count == 1 { "1 widget".to_owned() } else { format!("{} widgets", page.count) };
    if page.unsaved { format!("{count}, {}", crate::chrome::PAGE_NOT_SAVED) } else { count }
}

fn name(ctx: &egui::Context, model: &Model, laid: &Laid, ctl: Ctl, frame: &Frame) -> Named {
    let side = model.side.as_ref();
    let bar = &model.bar;
    match ctl {
        Ctl::Campaign => {
            let chip = side.and_then(|side| side.campaign.as_ref());
            Named::button(SWITCH_CAMPAIGN).with(|n| {
                n.value = chip.map(|chip| chip.mods.as_ref().map_or_else(|| chip.title.clone(), |mods| format!("{}, {mods}", chip.title)));
                n.expanded = Some(false);
            })
        }
        Ctl::Map => Named::button(crate::chrome::CAMPAIGN_MAP).with(|n| n.selected = side.map(|side| side.map_current)),
        Ctl::Simulator => Named::button(crate::chrome::NAVAL_SIMULATOR).with(|n| n.selected = side.map(|side| side.simulator_current)),
        Ctl::Analytics => Named::button(crate::chrome::ANALYTICS).with(|n| n.expanded = side.map(|side| side.analytics_open)),
        Ctl::AddPage => Named::button(crate::arrange::ADD_PAGE),
        Ctl::Page(at) => match side.and_then(|side| side.pages.get(at)) {
            Some(page) => Named::button(page.label.clone()).with(|n| {
                n.selected = Some(page.current);
                n.description = Some(page_description(page));
            }),
            None => Named::button(String::new()),
        },
        Ctl::Archive => Named::button(crate::chrome::LIBRARY).with(|n| n.expanded = side.map(|side| side.archive)),
        Ctl::AddRecording => Named::button(crate::chrome::OPEN_RECORDING),
        Ctl::Search => Named::button(crate::chrome::SEARCH),
        Ctl::Line(at) => match side.and_then(|side| side.library.get(at)) {
            Some(LibLine::Row(row)) => Named::button(row.spoken.clone()).with(|n| n.selected = Some(row.current)),
            Some(LibLine::Action(label, _)) => Named::button(label.clone()),
            Some(LibLine::Note(text, reason)) => Named::button(text.clone()).with(|n| {
                n.role = Role::Label;
                n.description.clone_from(reason);
            }),
            None => Named::button(String::new()),
        },
        Ctl::Upgrade(at) => match side.and_then(|side| side.library.get(at)) {
            Some(LibLine::Row(row)) => Named::button(format!("{} · {}", crate::chrome::UPGRADING_SAVE_FORMAT, row.title)).with(|n| {
                let progress = row.upgrade.and_then(|upgrade| upgrade.progress);
                n.role = Role::ProgressIndicator;
                n.value = progress.map(super::percentage);
                n.numeric = progress.map(|fraction| (f64::from(fraction), 0.0, 1.0));
            }),
            _ => Named::button(String::new()),
        },
        Ctl::Pin(at) => match side.and_then(|side| side.library.get(at)) {
            Some(LibLine::Row(row)) => {
                let pinned = row.edit.as_ref().and_then(|edit| edit.pinned);
                let verb = if pinned == Some(true) { "Unpin" } else { "Pin" };
                Named::button(format!("{verb} {}", row.title)).with(|n| n.selected = pinned)
            }
            _ => Named::button(String::new()),
        },
        Ctl::Close(at) => match side.and_then(|side| side.library.get(at)) {
            Some(LibLine::Row(row)) => Named::button(row.close.as_ref().map(|(_, name)| name.clone()).unwrap_or_default()),
            _ => Named::button(String::new()),
        },
        Ctl::Settings => Named::button(crate::chrome::SETTINGS).with(|n| n.selected = side.map(|side| side.settings_current)),
        Ctl::Recorder => Named::button(crate::chrome::OPEN_RECORDER),
        Ctl::Update => Named::button(String::new()),
        Ctl::Rail => Named::button(crate::chrome::RESIZE_SIDEBAR).with(|n| {
            n.role = Role::Splitter;
            n.numeric = laid.side.zip(side).map(|(shown, side)| (f64::from(shown.width()), f64::from(side.range.0), f64::from(side.range.1)));
        }),
        Ctl::Collapse => Named::button(collapse_name(model, laid)),
        Ctl::Scrim => Named::button(CLOSE_SIDEBAR).with(|n| n.role = Role::GenericContainer),
        Ctl::Country => match &bar.country {
            Some(chip) => Named::button(chip.spoken.clone()).with(|n| {
                n.role = Role::ComboBox;
                n.value = Some(chip.title.clone());
                n.expanded = Some(chip.open);
            }),
            None => Named::button("Country"),
        },
        Ctl::History => Named::button(crate::chrome::BRANCHES).with(|n| {
            n.role = Role::ComboBox;
            n.value = bar.history.clone();
        }),
        Ctl::Play => Named::button(bar.transport.as_ref().map_or(crate::chrome::PLAY, super::Transport::play_label)),
        Ctl::Steps => Named::button(SPEED_LEVELS).with(|n| {
            n.role = Role::Slider;
            if let Some(steps) = bar.transport.as_ref().filter(|t| t.open).map(|t| &t.steps) {
                n.value = Some(steps.spoken.clone());
                n.description = Some(match (&steps.missing, steps.level) {
                    (Some(_), _) => app_state::speeds::NO_LEVELS.to_owned(),
                    (None, Some(level)) => steps.hovers[usize::from(level.clamp(1, super::STEPS) - 1)].clone(),
                    (None, None) => steps.hovers.join(" · "),
                });
            }
        }),
        Ctl::Speed => Named::button(bar.transport.as_ref().map_or(SPEED, |t| t.speed_name)).with(|n| {
            n.role = Role::ComboBox;
            n.value = bar.transport.as_ref().filter(|t| t.open).map(|t| t.speed.clone());
            n.expanded = bar.transport.as_ref().map(|t| t.speed_open);
        }),
        Ctl::Edit | Ctl::ExportPage | Ctl::AddWidget | Ctl::ResetLayout => Named::button(super::action_word(bar, ctl)),
        Ctl::Discard => Named::button(crate::arrange::DISCARD),
        Ctl::Done => Named::button(crate::arrange::DONE),
        Ctl::DoneMenu => Named::button(SAVE_OPTIONS).with(|n| n.expanded = Some(kit_ui::popover_is_open(ctx, done_menu_id()))),
        Ctl::More => Named::button(MORE_TOOLS).with(|n| n.expanded = Some(kit_ui::popover_is_open(ctx, more_id()))),
        Ctl::Notices => Named::button(crate::chrome::NOTICES).with(|n| {
            n.expanded = Some(kit_ui::popover_is_open(ctx, notices_id()));
            n.value = bar.notices.map(|(worst, count)| format!("{count} · {}", severity_name(worst)));
        }),
        Ctl::Exporting => Named::button(bar.exporting.as_ref().map_or_else(|| SHOW_EXPORT.to_owned(), |chip| chip.spoken.clone())),
        Ctl::Agent => Named::button(AGENT_CHIP).with(|n| n.value = bar.agent.as_ref().map(|agent| format!("{agent} is controlling BattlePlan"))),
        Ctl::Aircraft => match &bar.aircraft {
            Some(chip) => Named::button(chip.spoken.clone()).with(|n| n.selected = Some(chip.open)),
            None => Named::button(String::new()),
        },
        Ctl::ZoomOut => Named::button(ZOOM_OUT).with(|n| n.value = model.timeline.as_ref().map(|t| line::span_label(frame.view(t).span()))),
        Ctl::ZoomIn => Named::button(ZOOM_IN).with(|n| n.value = model.timeline.as_ref().map(|t| line::span_label(frame.view(t).span()))),
        Ctl::Timeline => Named::button(crate::chrome::TIMELINE).with(|n| {
            n.role = Role::Slider;
            if let Some(t) = &model.timeline {
                n.value = Some(timeline_value(t));
                n.numeric = Some((t.position, t.extent.first, t.extent.last));
            }
        }),
        Ctl::Date => Named::button(SHOW_PLAYHEAD).with(|n| n.value = model.timeline.as_ref().and_then(date_value)),
        Ctl::Tool(Tool::PopOut) if bar.tools.as_ref().is_some_and(|tools| tools.popout == Some(true)) => Named::button(super::action_word(bar, ctl)).with(|n| n.selected = Some(true)),
        Ctl::Tool(tool) => Named::button(super::action_word(bar, ctl)).with(|n| {
            if let (Tool::Camera(at), Some(tools)) = (tool, &bar.tools) {
                n.selected = tools.camera.map(|(mode, _)| mode == at);
            }
            if tool == Tool::FullScreen {
                n.description = bar.tools.as_ref().and_then(|tools| tools.pane_cut.clone());
            }
        }),
        Ctl::Minimise => Named::button(MINIMISE),
        Ctl::Maximise => Named::button(if model.maximised { RESTORE } else { MAXIMISE }),
        Ctl::CloseWindow => Named::button(CLOSE_WINDOW),
    }
}

pub fn severity_name(severity: crate::components::Severity) -> &'static str {
    match severity {
        crate::components::Severity::Warning => "Warning",
        crate::components::Severity::Error => "Error",
    }
}

pub fn tool_name(tool: Tool) -> &'static str {
    match tool {
        Tool::Settings => crate::map_gear::MAP_SETTINGS,
        Tool::PopOut => crate::map::POP_OUT,
        Tool::FullScreen => FULL_SCREEN,
        Tool::Restart => crate::map::RESTART,
        Tool::Camera(at) => crate::map_controls::MODES.get(at).map_or("", |mode| mode.label),
        Tool::Overlays => crate::map_controls::OVERLAYS,
        Tool::Export => EXPORT_MAP,
        Tool::Mute => crate::chrome::MUTE,
    }
}

pub fn timeline_value(timeline: &super::Timeline) -> String {
    let marks: Vec<(i32, i32, String, bool)> = timeline.loads.iter().map(|(at, text)| (*at as i32, *at as i32, text.clone(), false)).chain(timeline.gaps.iter().map(|&(a, z)| (a.ceil() as i32, z.floor() as i32, format!("{} · {}–{}", crate::missing::RECORDING_GAP, widget_core::date::format_date_time(a.ceil() as i32), widget_core::date::format_date_time(z.floor() as i32)), true))).collect();
    crate::kept::slider_text(Some(timeline.position.floor() as i32), &marks)
}

pub fn date_value(timeline: &super::Timeline) -> Option<String> {
    widget_core::date::date_parts(timeline.position.floor() as i32).map(|parts| parts.full)
}

#[derive(Default)]
pub struct Playhead {
    nodes: Vec<(egui::accesskit::NodeId, Ctl, egui::accesskit::Node)>,
    hour: Option<i32>,
}

impl Playhead {
    pub fn learn(&mut self, update: &egui::accesskit::TreeUpdate, timeline: Option<&super::Timeline>) {
        let ids = [Ctl::Timeline, Ctl::Date].map(|ctl| (ctl, id_of(ctl).accesskit_id()));
        self.nodes = update.nodes.iter().filter_map(|(id, node)| ids.iter().find(|(_, at)| at == id).map(|(ctl, _)| (*id, *ctl, node.clone()))).collect();
        self.hour = timeline.map(|timeline| timeline.position.floor() as i32);
    }

    pub fn moved(&mut self, timeline: &super::Timeline) -> Vec<(egui::accesskit::NodeId, egui::accesskit::Node)> {
        let hour = timeline.position.floor() as i32;
        if self.hour == Some(hour) {
            return Vec::new();
        }
        self.hour = Some(hour);
        self.nodes
            .iter_mut()
            .map(|(id, ctl, node)| {
                match ctl {
                    Ctl::Timeline => {
                        node.set_value(timeline_value(timeline));
                        node.set_numeric_value(timeline.position);
                    }
                    _ => {
                        if let Some(value) = date_value(timeline) {
                            node.set_value(value);
                        }
                    }
                }
                (*id, node.clone())
            })
            .collect()
    }
}

fn tooltip(ctl: Ctl) -> bool {
    matches!(ctl, Ctl::Collapse | Ctl::AddPage | Ctl::AddRecording | Ctl::Pin(_) | Ctl::Close(_) | Ctl::Settings | Ctl::Recorder | Ctl::Edit | Ctl::ExportPage | Ctl::AddWidget | Ctl::ResetLayout | Ctl::More | Ctl::Notices | Ctl::ZoomIn | Ctl::ZoomOut | Ctl::Tool(_) | Ctl::Minimise | Ctl::Maximise | Ctl::CloseWindow | Ctl::Play | Ctl::Speed)
}

fn shows_label(ctx: &egui::Context, kit: &Kit, laid: &Laid, ctl: Ctl, tip: &str) -> bool {
    let Some(owner) = laid.find(ctl).and_then(|control| control.owner) else { return false };
    laid.items.iter().filter(|item| item.owner == Some(owner)).any(|item| {
        let Kind::Text { text, role, .. } = &item.kind else { return false };
        if chrome_controls::tip::adds(Some(text), tip).is_some() {
            return false;
        }
        let rect = egui_rect(item.rect);
        let visible = item.clip.map_or(rect, |clip| rect.intersect(egui_rect(clip)));
        crate::menu::measure(ctx).width(text, &kit.tokens.type_scale.get(*role)) <= visible.width().ceil()
    })
}

fn sense(model: &Model, ctl: Ctl, page_stop: Option<usize>) -> egui::Sense {
    match ctl {
        Ctl::Page(at) if page_stop != Some(at) => egui::Sense::CLICK | egui::Sense::DRAG,
        Ctl::Timeline => egui::Sense::drag(),
        Ctl::Rail | Ctl::Page(_) | Ctl::Date => egui::Sense::click_and_drag(),
        Ctl::Search => egui::Sense::CLICK,
        Ctl::Upgrade(_) => egui::Sense::hover(),
        Ctl::Line(at) if matches!(model.side.as_ref().and_then(|side| side.library.get(at)), Some(LibLine::Note(_, None))) => egui::Sense::hover(),
        _ => egui::Sense::click(),
    }
}

fn page_stop(ctx: &egui::Context, model: &Model, laid: &Laid) -> Option<usize> {
    let shown: Vec<usize> = laid
        .controls()
        .filter(|(.., rect, clip)| clip.map_or(*rect, |clip| super::layout::intersect(*rect, clip)).height() >= 1.0)
        .filter_map(|(_, ctl, ..)| match ctl {
            Ctl::Page(at) => Some(at),
            _ => None,
        })
        .collect();
    let focused = shown.iter().copied().find(|at| ctx.memory(|memory| memory.has_focus(id_of(Ctl::Page(*at)))));
    let current = model.side.as_ref().and_then(|side| side.pages.iter().position(|page| page.current)).filter(|at| shown.contains(at));
    focused.or(current).or_else(|| shown.first().copied())
}

pub fn page_step(at: usize, count: usize, key: egui::Key) -> Option<usize> {
    let last = count.checked_sub(1)?;
    match key {
        egui::Key::ArrowUp => Some(at.saturating_sub(1)),
        egui::Key::ArrowDown => Some((at + 1).min(last)),
        egui::Key::Home => Some(0),
        egui::Key::End => Some(last),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
    Frame,
    Over,
    Tools,
    Camera,
    Overlays,
}

struct Stop {
    ctl: Ctl,
    rect: Rect,
    side: bool,
    owner: Owner,
    sense: egui::Sense,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Band {
    Side,
    Title,
    Line,
}

#[derive(Clone, Copy)]
struct Reading(Band, f32, f32);

impl Reading {
    fn cmp_reading(self, other: Reading) -> std::cmp::Ordering {
        self.0.cmp(&other.0).then(self.1.total_cmp(&other.1)).then(self.2.total_cmp(&other.2))
    }
}

impl Stop {
    fn reading(&self, line: Option<Rect>) -> Reading {
        if self.side {
            let y = if self.ctl == Ctl::Rail { f32::INFINITY } else { self.rect.y0 };
            return Reading(Band::Side, y, self.rect.x0);
        }
        let below = line.is_some_and(|line| f32::midpoint(self.rect.y0, self.rect.y1) >= line.y0);
        Reading(if below { Band::Line } else { Band::Title }, 0.0, self.rect.x0)
    }
}


pub struct Wiring<'w, 's> {
    pub kit: &'w Kit,
    pub shown: &'w Shown<'s>,
    pub model: &'w Model,
    pub search: &'w mut String,
    pub acts: &'w mut Vec<Act>,
}

pub const AGENT_CHIP: &str = "Agent · Stop";

fn app(acts: &mut Vec<Act>, event: AppEvent) {
    acts.push(Act::app(event));
}

pub fn interact(ui: &mut egui::Ui, frame: &mut Frame, w: Wiring<'_, '_>) {
    let Some(laid) = frame.laid.clone() else { return };
    let Wiring { kit, shown, model, search, acts } = w;
    let c = &kit.c;
    if model.bar.notices.is_none() && kit_ui::popover_is_open(ui.ctx(), notices_id()) {
        kit_ui::popover_close(ui.ctx(), notices_id(), false);
    }
    frame.least = f64::from(c.line_zoom_min_hours_count);
    let ctx = ui.ctx().clone();
    let mut look = Look { glow: std::mem::take(&mut frame.look.glow), ..Look::default() };
    if model.side.as_ref().is_some_and(|side| side.archive)
        && search.is_empty()
        && ctx.memory(|memory| memory.has_focus(crate::chrome::search_id()))
        && !kit_ui::any_popover_open(&ctx)
        && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        if laid.scrim.is_some() {
            crate::chrome::dismiss_archive(&ctx);
        } else {
            crate::chrome::set_archive(&ctx, false);
            ctx.memory_mut(|memory| memory.request_focus(id_of(Ctl::Archive)));
        }
    }
    let mut glowing = Vec::new();
    let pointer = ctx.pointer_hover_pos();
    window_edges(ui, model.maximised, laid.size, c.caption_resize_edge, acts);
    caption_drag(ui, &laid, model, acts);
    let mut responses: Vec<(Ctl, egui::Response)> = Vec::new();
    let span = laid.controls().filter(|(_, ctl, ..)| matches!(ctl, Ctl::Tool(_) | Ctl::More)).map(|(.., rect, _)| rect).reduce(|a, b| Rect::new(a.x0.min(b.x0), a.y0.min(b.y0), a.x1.max(b.x1), a.y1.max(b.y1)));
    let mut tools = span.map(|tools| {
        let mut group = ui.new_child(egui::UiBuilder::new().id_salt("frame map tools").max_rect(egui_rect(tools)));
        ctx.accesskit_node_builder(group.unique_id(), |node| {
            node.set_role(Role::Toolbar);
            node.set_label(MAP_TOOLS);
        });
        let camera = group.new_child(egui::UiBuilder::new().id_salt("frame camera").max_rect(egui_rect(tools)));
        ctx.accesskit_node_builder(camera.unique_id(), |node| {
            node.set_role(Role::Group);
            node.set_label(crate::map_controls::CAMERA);
        });
        let overlays = group.new_child(egui::UiBuilder::new().id_salt("frame camera overlays").max_rect(egui_rect(tools)));
        ctx.accesskit_node_builder(overlays.unique_id(), |node| {
            node.set_role(Role::Group);
            node.set_label(crate::map_controls::CAMERA_OVERLAYS);
        });
        (group, camera, overlays)
    });
    let mut over = laid.scrim.map(|(full, _)| full).or(laid.side.filter(|_| laid.peeking)).map(|covered| {
        let id = egui::Id::new("frame sidebar over");
        let covered = egui_rect(covered);
        egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(covered.min).show(&ctx, |area| {
            area.allocate_space(covered.size());
        });
        ui.new_child(egui::UiBuilder::new().layer_id(egui::LayerId::new(egui::Order::Foreground, id)).max_rect(ui.max_rect()))
    });
    let page_stop = page_stop(&ctx, model, &laid);
    let mut stops: Vec<Stop> = Vec::new();
    for (at, ctl, skin, rect, clip) in laid.controls() {
        let shown_rect = clip.map_or(rect, |clip| super::layout::intersect(rect, clip));
        if shown_rect.width() < 1.0 || shown_rect.height() < 1.0 {
            continue;
        }
        let side = laid.items[at].zone == super::layout::Zone::Side;
        let owner = match (ctl, side) {
            (_, true) if over.is_some() => Owner::Over,
            (Ctl::Tool(Tool::Camera(_)), _) => Owner::Camera,
            (Ctl::Tool(Tool::Overlays), _) => Owner::Overlays,
            (Ctl::Tool(_) | Ctl::More, _) => Owner::Tools,
            _ => Owner::Frame,
        };
        if matches!(skin.hover, super::layout::Hover::Glow | super::layout::Hover::Fill) || skin.button.is_some() {
            glowing.push(ctl);
        }
        stops.push(Stop { ctl, rect: shown_rect, side, owner, sense: sense(model, ctl, page_stop) });
    }
    for placed in &laid.items {
        if let Kind::Hidden(ctl) = placed.kind {
            let rect = placed.clip.map_or(placed.rect, |clip| super::layout::intersect(placed.rect, clip));
            if rect.width() >= 1.0 && rect.height() >= 1.0 {
                let side = placed.zone == super::layout::Zone::Side;
                stops.push(Stop { ctl, rect, side, owner: if side && over.is_some() { Owner::Over } else { Owner::Frame }, sense: egui::Sense::click() });
            }
        }
    }
    let geometry = model.timeline.as_ref().zip(laid.line).map(|(timeline, tl)| (Geometry::of(c, tl, frame.view(timeline), timeline.drawn), timeline, tl));
    if let Some((geometry, _, tl)) = &geometry {
        stops.push(Stop { ctl: Ctl::Date, rect: geometry.knob_rect(c, *tl), side: false, owner: Owner::Frame, sense: sense(model, Ctl::Date, page_stop) });
    }
    if let Some(rail) = rail(&laid, c.rail_width) {
        stops.push(Stop { ctl: Ctl::Rail, rect: rail, side: true, owner: Owner::Frame, sense: sense(model, Ctl::Rail, page_stop) });
    }
    stops.sort_by(|a, b| a.reading(laid.line).cmp_reading(b.reading(laid.line)));
    for stop in stops {
        let owner: &mut egui::Ui = match (stop.owner, &mut tools, &mut over) {
            (Owner::Over, _, Some(over)) => over,
            (Owner::Camera, Some((_, camera, _)), _) => camera,
            (Owner::Overlays, Some((.., overlays)), _) => overlays,
            (Owner::Tools, Some((group, ..)), _) => group,
            _ => &mut *ui,
        };
        let sense = if model.enabled(stop.ctl) { stop.sense } else { egui::Sense::hover() };
        let response = owner.interact(egui_rect(stop.rect), id_of(stop.ctl), sense);
        let response = if stop.ctl == Ctl::Rail { response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal) } else { response };
        responses.push((stop.ctl, response));
        if stop.ctl == Ctl::Search
            && let Some(rect) = laid.slot(Slot::Search)
        {
            let sole = model.side.as_ref().and_then(|side| side.sole.as_ref());
            crate::chrome::search_slot(owner, kit, egui_rect(rect), shown.app, search, sole, acts);
        }
    }
    if let Some((geometry, timeline, tl)) = &geometry {
        timeline_loads(ui, kit, timeline, *tl, geometry);
    }
    page_note(ui, kit, model, &laid);
    let play_shortcut = shown.app.keymap().first(app_state::keys::Action::Play);
    for (ctl, response) in &responses {
        if response.hovered() && model.enabled(*ctl) {
            look.hovered = Some(*ctl);
        }
        if response.is_pointer_button_down_on() {
            look.pressed = Some(*ctl);
        }
        if *ctl == Ctl::Steps {
            look.step_hover = step_at(&ctx, c, response);
        }
        if chrome_controls::focus::ring(response) {
            look.focused = Some(*ctl);
        }
        if matches!(*ctl, Ctl::Search | Ctl::Scrim) {
            ctx.accesskit_node_builder(response.id, |node| node.set_role(Role::GenericContainer));
            continue;
        }
        let named = name(&ctx, model, &laid, *ctl, frame);
        let enabled = model.enabled(*ctl);
        response.widget_info(|| {
            let mut info = egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, named.label.as_str());
            info.selected = named.selected;
            info
        });
        ctx.accesskit_node_builder(response.id, |node| {
            node.set_role(named.role);
            node.set_label(named.label.as_str());
            if !enabled {
                node.set_disabled();
            } else if *ctl == Ctl::Play && let Some(shortcut) = play_shortcut {
                node.set_keyboard_shortcut(shortcut.to_string());
            }
            if let Some(value) = &named.value {
                node.set_value(value.as_str());
            }
            if let Some(expanded) = named.expanded {
                node.set_expanded(expanded);
            }
            if let Some(description) = &named.description {
                node.set_description(description.as_str());
            }
            if let Some((value, min, max)) = named.numeric {
                node.set_numeric_value(value);
                node.set_min_numeric_value(min);
                node.set_max_numeric_value(max);
                if enabled && named.role != Role::ProgressIndicator {
                    node.add_action(Action::Increment);
                    node.add_action(Action::Decrement);
                }
            }
        });
    }
    if look.hovered.is_none()
        && let Some(at) = pointer
    {
        look.hovered = laid.hit(at.x, at.y).filter(|ctl| matches!(ctl, Ctl::Line(_)));
    }
    let mut hover_owner: Option<Ctl> = None;
    for (ctl, response) in responses {
        if !model.enabled(ctl) {
            continue;
        }
        let flying = model.bar.aircraft.as_ref().is_some_and(|chip| chip.open);
        let opened = (ctl == Ctl::More && laid.aircraft_folded && flying) || (ctl == Ctl::Aircraft && flying);
        let tip = match ctl {
            Ctl::Page(at) if response.hovered() => model.side.as_ref().and_then(|side| side.pages.get(at)).filter(|page| !page.renaming).map(|page| {
                let description = page_description(page);
                if shows_label(&ctx, kit, &laid, ctl, &page.label) { description } else { format!("{} · {description}", page.label) }
            }),
            Ctl::Country => model.bar.country.as_ref().filter(|chip| !chip.open).map(|chip| match &chip.note {
                Some(note) => format!("{} · {note}", chip.spoken),
                None => chip.spoken.clone(),
            }),
            Ctl::History => model.bar.history.as_ref().map(|history| format!("{} · {history}", crate::chrome::BRANCHES)),
            Ctl::Play => {
                let label = name(&ctx, model, &laid, ctl, frame).label;
                Some(match play_shortcut {
                    Some(shortcut) => format!("{label} · {shortcut}"),
                    None => label,
                })
            }
            Ctl::Aircraft => model.bar.aircraft.as_ref().map(|chip| chip.tip.clone()),
            Ctl::Exporting => Some(SHOW_EXPORT.to_owned()),
            Ctl::Agent => model.bar.agent.as_ref().map(|agent| format!("{agent} is controlling this window. Stop ends its control until BattlePlan restarts.")),
            Ctl::Steps => model.bar.transport.as_ref().zip(look.step_hover.filter(|_| response.hovered())).map(|(t, k)| match &t.steps.missing {
                Some(_) => app_state::speeds::NO_LEVELS.to_owned(),
                None => t.steps.hovers[usize::from(k.clamp(1, super::STEPS) - 1)].clone(),
            }),
            _ => match super::cue(model, &laid, ctl) {
                Some(cut) => Some(format!("{} · {cut}", name(&ctx, model, &laid, ctl, frame).label)),
                None => tooltip(ctl).then(|| name(&ctx, model, &laid, ctl, frame).label),
            },
        }
        .filter(|tip| !(opened || response.hovered() && shows_label(&ctx, kit, &laid, ctl, tip)));
        let response = match tip {
            Some(tip) if !tip.is_empty() => {
                let side = laid.side.filter(|_| matches!(ctl, Ctl::Page(_) | Ctl::AddPage | Ctl::AddRecording | Ctl::Recorder));
                kit_ui::on_hover_tooltip_in(response, kit, &tip, true, side.map(egui_rect))
            }
            _ => response,
        };
        if matches!(ctl, Ctl::Close(_) | Ctl::Pin(_) | Ctl::Upgrade(_)) && response.hovered() {
            hover_owner = Some(ctl);
        }
        act(ui, frame, &laid, model, shown, kit, ctl, &response, acts, &mut look);
        side_icon_asked(&ctx, ctl, &response);
    }
    if let Some(Ctl::Close(at) | Ctl::Pin(at) | Ctl::Upgrade(at)) = hover_owner {
        look.hovered = Some(Ctl::Line(at));
    }
    if ctx.data_mut(|data| data.remove_temp::<bool>(crate::chrome::clear_search_id())).unwrap_or(false) {
        search.clear();
    }
    let menu = page_menu_id();
    if kit_ui::popover_is_open(&ctx, menu)
        && let Some((page, anchor)) = ctx.data(|data| data.get_temp::<(app_state::layout::PageId, egui::Rect)>(menu.with("page")))
    {
        crate::popovers::page_actions(&ctx, kit, shown.app, &page, menu, AnchorRect::of(anchor), acts);
        if kit_ui::popover_is_open(&ctx, menu)
            && let Some(at) = model.side.as_ref().and_then(|side| side.pages.iter().position(|row| row.id == page))
        {
            look.hovered = Some(Ctl::Page(at));
        }
    }
    side_icon_menu(&ctx, kit, shown.app, acts);
    sidebar_over_keys(ui, model, &laid);
    body_stops(ui, kit, shown, model, &laid, acts);
    stack_dividers(&ctx, kit, shown, egui_rect(laid.main), acts);
    let sidebar = over.as_mut().unwrap_or(ui);
    slots(sidebar, &laid, model, shown, kit, acts, &mut look);
    scroll(sidebar, kit, frame, &laid);
    map_settings(&ctx, kit, shown, acts);
    crate::chrome::failed_saves_over(&ctx, kit, shown.app, acts);
    let dt = if frame.look.hovered != look.hovered { 0.0 } else { ctx.input(|i| i.stable_dt) };
    let duration = std::time::Duration::from_millis(u64::from(c.side_glow_ms)).as_secs_f32();
    let rate = if kit.reduced || duration <= 0.0 { 1.0 } else { dt / duration };
    if look.step_glow(&glowing, rate) {
        ctx.request_repaint();
    }
    frame.look = look;
}

fn side_icon_menu_id() -> egui::Id {
    egui::Id::new("sidebar icon menu")
}

fn side_icon_asked(ctx: &egui::Context, ctl: Ctl, response: &egui::Response) {
    let (key, label) = match ctl {
        Ctl::Map => (crate::icon_style::MAP, crate::chrome::CAMPAIGN_MAP),
        Ctl::Simulator => (crate::icon_style::SIMULATOR, crate::chrome::NAVAL_SIMULATOR),
        Ctl::Analytics => (crate::icon_style::ANALYTICS, crate::chrome::ANALYTICS),
        Ctl::Archive => (crate::icon_style::LIBRARY, crate::chrome::LIBRARY),
        _ => return,
    };
    let keyed = response.has_focus() && ctx.input_mut(|input| input.consume_key(egui::Modifiers::SHIFT, egui::Key::F10));
    let anchor = if response.secondary_clicked() {
        egui::Rect::from_min_size(response.interact_pointer_pos().unwrap_or(response.rect.left_bottom()), egui::Vec2::ZERO)
    } else if keyed {
        response.rect
    } else {
        return;
    };
    ctx.data_mut(|data| data.insert_temp(side_icon_menu_id().with("target"), (key.to_owned(), label.to_owned(), anchor)));
    kit_ui::popover_open(ctx, side_icon_menu_id(), Some(response.id));
}

fn side_icon_menu(ctx: &egui::Context, kit: &Kit, app: &app_state::app::App, acts: &mut Vec<Act>) {
    let id = side_icon_menu_id();
    if !kit_ui::popover_is_open(ctx, id) {
        return;
    }
    let Some((key, label, anchor)) = ctx.data(|data| data.get_temp::<(String, String, egui::Rect)>(id.with("target"))) else { return };
    let settings = app.settings().value();
    let target = crate::icon_style::Target::Sidebar(key);
    let (choices, items): (Vec<crate::icon_style::Choice>, Vec<kit_ui::MenuItem<'_>>) = crate::icon_style::entries(settings, &target).into_iter().unzip();
    let title = format!("{label}: {}", crate::icon_style::ICON_MENU);
    let out = kit_ui::context_menu(ctx, kit, id, AnchorRect::of(anchor), &title, &items);
    if let Some(choice) = out.chosen.and_then(|at| choices.get(at).copied()) {
        crate::icon_style::choose(ctx, settings, (target, &label), anchor, choice, acts);
    }
    if out.closed {
        kit_ui::popover_close(ctx, id, false);
    }
}

fn hand_on(ctx: &egui::Context, to: Ctl) {
    if kit_ui::keyboard_led(ctx) {
        ctx.memory_mut(|memory| memory.request_focus(id_of(to)));
    }
}

pub fn widget_stop_id(placement: app_state::layout::PlacementId) -> egui::Id {
    egui::Id::new(("frame widget stop", placement.0))
}

pub fn map_stop_id() -> egui::Id {
    egui::Id::new("frame map stop")
}

pub const RESIZE_VIEWS: &str = "Resize Views";

fn stack_dividers(ctx: &egui::Context, kit: &Kit, shown: &Shown<'_>, main: egui::Rect, acts: &mut Vec<Act>) {
    let state = shown.app;
    if state.location() != Location::Analytics || crate::arrange::editing(state).is_some() || state.campaigns().shown().is_none() {
        return;
    }
    let c = &kit.c;
    let grab = c.stack_grab;
    for spot in shown.spots {
        let Some((owner, at)) = app_base::stack::owner_of(spot.placement) else { continue };
        let (Some(top), Some(placement)) = (shown.spots.iter().find(|other| other.placement == owner), state.pages().placement(owner)) else { continue };
        let Some(laid) = app_base::stack::lay(&placement.stack, scene_marks::Rect::new(top.rect.left(), top.rect.top(), top.rect.right(), top.rect.bottom()), c.stack_least_height) else { continue };
        let line = spot.rect.top();
        if !main.y_range().contains(line) {
            continue;
        }
        let strip = egui::Rect::from_center_size(egui::pos2(spot.rect.center().x, line), egui::vec2(spot.rect.width(), grab));
        let id = egui::Id::new(("stack divider", owner.0, at));
        egui::Area::new(id).order(egui::Order::Middle).fixed_pos(strip.min).interactable(true).show(ctx, |ui| {
            let (_, response) = ui.allocate_exact_size(strip.size(), egui::Sense::drag());
            ctx.accesskit_node_builder(response.id, |node| {
                node.set_role(Role::Splitter);
                node.set_label(RESIZE_VIEWS);
            });
            let hot = response.hovered() || response.dragged();
            if hot {
                ctx.set_cursor_icon(egui::CursorIcon::ResizeVertical);
            }
            let rest = if hot { egui::Stroke::new(c.control_stroke, kit.ink(c.primary_band)) } else { egui::Stroke::new(kit.hairline(), kit.ink(c.divider_line)) };
            ui.painter().with_clip_rect(main).hline(spot.rect.x_range(), line, rest);
            let pointer = response.interact_pointer_pos().map(|pos| pos.y);
            if response.dragged()
                && let Some(y) = pointer
            {
                let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, id)).with_clip_rect(main);
                painter.hline(spot.rect.x_range(), y, egui::Stroke::new(c.control_stroke, kit.ink(c.primary_band)));
            }
            if response.drag_stopped()
                && let Some(y) = pointer
                && let Some(stack) = app_base::stack::resized(&laid, at.saturating_sub(1), y, c.stack_least_height)
            {
                app(acts, AppEvent::Frames(app_state::frame::FramesEvent::Set(owner, app_state::layout::Change::Stack(stack))));
            }
        });
    }
}

fn body_stops(ui: &egui::Ui, kit: &Kit, shown: &Shown<'_>, model: &Model, laid: &Laid, acts: &mut Vec<Act>) {
    use app_state::input::Surface;
    use app_state::map::MapSurface;
    let app = shown.app;
    let ctx = ui.ctx();
    let mut stops: Vec<(Surface, egui::Rect, &str)> = match app.location() {
        Location::Analytics if crate::arrange::editing(app).is_none() && app.campaigns().shown().is_some() => {
            let mut spots: Vec<_> = shown.spots.iter().map(|spot| (Surface::Widget(spot.placement), spot.rect, spot.title.as_str())).collect();
            spots.sort_by(|a, b| a.1.top().total_cmp(&b.1.top()).then(a.1.left().total_cmp(&b.1.left())));
            spots
        }
        Location::Map if app.map_place() == Some(MapSurface::Page) => vec![(Surface::Map(0), egui_rect(laid.main), crate::chrome::CAMPAIGN_MAP)],
        _ => Vec::new(),
    };
    stops.retain(|(_, rect, _)| rect.is_positive());
    let held = match (app.input().focus(), app.map_place()) {
        (Surface::Map(_), Some(MapSurface::Widget(placement))) => Some(Surface::Widget(placement)),
        (Surface::Map(_), Some(MapSurface::Page)) => Some(Surface::Map(0)),
        (Surface::Map(_) | Surface::Dashboard, _) => None,
        (surface, _) => Some(surface),
    };
    let back = ctx.input(|input| input.events.iter().any(|event| matches!(event, egui::Event::Key { key: egui::Key::Tab, pressed: true, modifiers, .. } if modifiers.shift)));
    for (surface, rect, title) in &stops {
        let id = stop_id(*surface);
        let response = ui.interact(*rect, id, egui::Sense::focusable_noninteractive());
        ctx.accesskit_node_builder(id, |node| {
            node.set_role(Role::Group);
            node.set_label(*title);
        });
        if response.gained_focus() && held != Some(*surface) {
            crate::popovers::keys_arrived(ctx, *surface);
            acts.push(Act::KeysInto { into: *surface, back });
        }
    }
    let step = ctx.input_mut(|input| {
        if input.consume_key(egui::Modifiers::SHIFT, egui::Key::F6) || input.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::F6) {
            Some(true)
        } else {
            (input.consume_key(egui::Modifiers::NONE, egui::Key::F6) || input.consume_key(egui::Modifiers::CTRL, egui::Key::F6)).then_some(false)
        }
    });
    if let Some(back) = step {
        region_step(ctx, model, laid, &stops, back, acts);
    }
    let opened = (app.location(), app.pages().document().shown.clone());
    let fresh_id = egui::Id::new("frame page opened");
    let pointed = ctx.input(|input| input.pointer.any_pressed());
    let fresh = ctx.data_mut(|data| {
        let (seen, fresh) = data.get_temp::<(Option<(Location, app_state::layout::PageId)>, bool)>(fresh_id).unwrap_or((None, false));
        let fresh = if seen.as_ref() != Some(&opened) { true } else { fresh && !pointed };
        data.insert_temp(fresh_id, (Some(opened), fresh));
        fresh
    });
    let tabbed = ctx.input(|input| input.events.iter().any(|event| matches!(event, egui::Event::Key { key: egui::Key::Tab, pressed: true, modifiers, .. } if modifiers.is_none())));
    let inside = ctx.memory(|memory| memory.focused()).is_some_and(|id| stops.iter().any(|(surface, ..)| stop_id(*surface) == id));
    if fresh && tabbed && !inside && step.is_none() && !kit_ui::any_popover_open(ctx)
        && let Some((into, ..)) = stops.first()
    {
        ctx.memory_mut(|memory| {
            memory.move_focus(egui::FocusDirection::None);
            memory.request_focus(stop_id(*into));
        });
        ctx.data_mut(|data| data.insert_temp(fresh_id, (Some((app.location(), app.pages().document().shown.clone())), false)));
        crate::popovers::keys_arrived(ctx, *into);
        acts.push(Act::KeysInto { into: *into, back: false });
    }
    if let Some(surface) = held.filter(|surface| stops.iter().any(|(stop, ..)| stop == surface)) {
        let id = stop_id(surface);
        if !ctx.memory(|memory| memory.has_focus(id)) {
            ctx.memory_mut(|memory| memory.request_focus(id));
        }
    }
    let map_held = held == Some(Surface::Map(0)) || matches!((held, app.map_place()), (Some(Surface::Widget(placement)), Some(MapSurface::Widget(tile))) if placement == tile);
    if map_held && kit_ui::keyboard_led(ctx) {
        let area = match app.map_place() {
            Some(MapSurface::Widget(_)) => shown.map_tile.unwrap_or_else(|| egui_rect(laid.main)),
            _ => egui_rect(laid.main),
        };
        match shown.map_ring {
            Some(control) => map_ring(ctx, kit, control, area),
            None if held == Some(Surface::Map(0)) => {
                let layer = egui::LayerId::new(egui::Order::Foreground, map_stop_id());
                ctx.layer_painter(layer).extend(chrome_controls::focus::ring_shapes(&kit.tokens, area, egui::CornerRadius::ZERO, true));
            }
            None => {}
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Sidebar,
    TitleBar,
    Page,
}

pub fn next_region(regions: &[Region], current: Option<Region>, back: bool) -> Option<Region> {
    let count = regions.len();
    if count == 0 {
        return None;
    }
    let at = current.and_then(|current| regions.iter().position(|region| *region == current));
    let next = match (at, back) {
        (None, false) => 0,
        (None, true) => count - 1,
        (Some(at), false) => (at + 1) % count,
        (Some(at), true) => (at + count - 1) % count,
    };
    Some(regions[next])
}

fn region_step(ctx: &egui::Context, model: &Model, laid: &Laid, stops: &[(app_state::input::Surface, egui::Rect, &str)], back: bool, acts: &mut Vec<Act>) {
    let first = |area: egui::Rect, across: bool| {
        laid.controls()
            .filter(|(_, ctl, _, rect, _)| model.enabled(*ctl) && area.contains(egui_rect(*rect).center()))
            .min_by(|a, b| if across { a.3.x0.total_cmp(&b.3.x0) } else { a.3.y0.total_cmp(&b.3.y0).then(a.3.x0.total_cmp(&b.3.x0)) })
            .map(|(_, ctl, ..)| ctl)
    };
    let side = laid.side.map(egui_rect).filter(|side| side.is_positive());
    let bar = egui_rect(laid.bar).union(laid.line.map_or(egui::Rect::NOTHING, egui_rect));
    let sidebar = side.and_then(|side| first(side, false));
    let title = first(egui_rect(laid.bar), true);
    let regions: Vec<Region> = [(Region::Sidebar, sidebar.is_some()), (Region::TitleBar, title.is_some()), (Region::Page, !stops.is_empty())]
        .into_iter()
        .filter_map(|(region, shown)| shown.then_some(region))
        .collect();
    let current = ctx.memory(|memory| memory.focused()).and_then(|id| {
        if stops.iter().any(|(surface, ..)| stop_id(*surface) == id) {
            return Some(Region::Page);
        }
        let at = ctx.read_response(id)?.rect.center();
        if side.is_some_and(|side| side.contains(at)) {
            Some(Region::Sidebar)
        } else if bar.contains(at) {
            Some(Region::TitleBar)
        } else {
            Some(Region::Page)
        }
    });
    match next_region(&regions, current, back) {
        Some(Region::Sidebar) => ctx.memory_mut(|memory| memory.request_focus(id_of(sidebar.expect("a sidebar region has a control")))),
        Some(Region::TitleBar) => ctx.memory_mut(|memory| memory.request_focus(id_of(title.expect("a title region has a control")))),
        Some(Region::Page) => {
            let (into, ..) = stops[0];
            ctx.memory_mut(|memory| memory.request_focus(stop_id(into)));
            crate::popovers::keys_arrived(ctx, into);
            acts.push(Act::KeysInto { into, back: false });
        }
        None => {}
    }
}

pub fn map_ring(ctx: &egui::Context, kit: &Kit, control: egui::Rect, area: egui::Rect) {
    let from = Rect::new(control.left(), control.top(), control.right(), control.bottom());
    let [_, outer] = scene_controls::paint::ring_bands(&kit.tokens, from, 0.0, 1.0, false);
    let reach = egui::Rect::from_min_max(egui::pos2(outer.rect.x0, outer.rect.y0), egui::pos2(outer.rect.x1, outer.rect.y1));
    let layer = egui::LayerId::new(egui::Order::Foreground, map_stop_id().with("control"));
    ctx.layer_painter(layer).with_clip_rect(area).extend(chrome_controls::focus::ring_shapes(&kit.tokens, control, egui::CornerRadius::ZERO, !area.contains_rect(reach)));
}

fn stop_id(surface: app_state::input::Surface) -> egui::Id {
    match surface {
        app_state::input::Surface::Widget(placement) => widget_stop_id(placement),
        _ => map_stop_id(),
    }
}

fn sidebar_over_keys(ui: &mut egui::Ui, model: &Model, laid: &Laid) {
    let ctx = ui.ctx().clone();
    if !model.narrow && model.bar.sidebar_shown && sidebar_over(&ctx) {
        ctx.data_mut(|data| data.remove_temp::<bool>(over_id()));
    }
    let over = laid.scrim.is_some();
    if over && ctx.memory(|memory| memory.focused()).is_none_or(|id| egui::text_edit::TextEditState::load(&ctx, id).is_none()) && !kit_ui::any_popover_open(&ctx) && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        crate::chrome::dismiss_archive(&ctx);
    }
    if over == sidebar_over(&ctx) && ctx.data_mut(|data| data.remove_temp::<bool>(over_id().with("focus"))).is_some() {
        let first = laid.controls().find(|&(at, ctl, ..)| ctl != Ctl::Scrim && model.enabled(ctl) && laid.items[at].zone == super::layout::Zone::Side).map(|(_, ctl, ..)| ctl);
        let target = if over && model.side.as_ref().is_some_and(|side| side.archive) {
            ctx.memory_mut(|memory| memory.request_focus(crate::chrome::search_id()));
            None
        } else if over {
            first
        } else {
            Some(Ctl::Collapse)
        };
        if let Some(ctl) = target {
            ctx.memory_mut(|memory| memory.request_focus(id_of(ctl)));
        }
    }
}

fn page_note(ui: &egui::Ui, kit: &Kit, model: &Model, laid: &Laid) {
    let (Some(note), Some(placed)) = (&model.bar.note, laid.items.iter().find(|p| p.kind == Kind::Region(super::layout::Region::Note))) else { return };
    let response = ui.interact(egui_rect(placed.rect), egui::Id::new("frame page note"), egui::Sense::hover());
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(Role::Status);
        node.set_live(egui::accesskit::Live::Polite);
        node.set_label(note.title.as_str());
        if let Some(value) = &note.value {
            node.set_value(value.as_str());
        }
    });
    if let Some(value) = &note.value {
        let _ = kit_ui::on_hover_tooltip(response, kit, value, true);
    }
}

fn timeline_loads(ui: &egui::Ui, kit: &Kit, timeline: &super::Timeline, tl: Rect, geometry: &Geometry) {
    let c = &kit.c;
    let (left, right) = (geometry.left, geometry.right);
    let reach = c.line_load_dot_size;
    for (k, (hour, text)) in timeline.loads.iter().enumerate() {
        let x = geometry.scale.x(*hour);
        if x < left || x > right {
            continue;
        }
        let y = tl.y0 + c.line_base_y - c.line_load_dot_rise;
        let at = Rect::new(tl.x0 + x - reach, y - reach, tl.x0 + x + reach, y + reach);
        let response = ui.interact(egui_rect(at), egui::Id::new(("frame timeline load", k)), egui::Sense::hover());
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_role(Role::Label);
            node.set_label(text.as_str());
        });
        let _ = kit_ui::on_hover_tooltip(response, kit, text, true);
    }
}

pub(crate) fn window_edges(ui: &mut egui::Ui, maximised: bool, (w, h): (f32, f32), e: f32, acts: &mut Vec<Act>) {
    if maximised {
        return;
    }
    use winit::window::ResizeDirection as D;
    let edges = [
        (D::NorthWest, Rect::new(0.0, 0.0, e, e), egui::CursorIcon::ResizeNorthWest),
        (D::NorthEast, Rect::new(w - e, 0.0, w, e), egui::CursorIcon::ResizeNorthEast),
        (D::SouthWest, Rect::new(0.0, h - e, e, h), egui::CursorIcon::ResizeSouthWest),
        (D::SouthEast, Rect::new(w - e, h - e, w, h), egui::CursorIcon::ResizeSouthEast),
        (D::North, Rect::new(e, 0.0, w - e, super::half(e)), egui::CursorIcon::ResizeNorth),
        (D::South, Rect::new(e, h - e, w - e, h), egui::CursorIcon::ResizeSouth),
        (D::West, Rect::new(0.0, e, e, h - e), egui::CursorIcon::ResizeWest),
        (D::East, Rect::new(w - e, e, w, h - e), egui::CursorIcon::ResizeEast),
    ];
    for (direction, rect, cursor) in edges {
        let rect = egui_rect(rect);
        let area = egui::Area::new(egui::Id::new(("window edge", format!("{direction:?}")))).order(egui::Order::Middle).fixed_pos(rect.min).sense(egui::Sense::DRAG).fade_in(false);
        let response = area.show(ui.ctx(), |edge| edge.allocate_space(rect.size())).response.on_hover_cursor(cursor);
        ui.ctx().move_to_top(response.layer_id);
        if response.drag_started() {
            acts.push(Act::Window(WindowAsk::Resize(direction)));
        }
    }
}

fn caption_drag(ui: &mut egui::Ui, laid: &Laid, model: &Model, acts: &mut Vec<Act>) {
    let bar = laid.bar;
    let top = Rect::new(bar.x0, bar.y0, bar.x1, bar.y0 + laid.find(Ctl::Collapse).map_or(bar.height(), |p| p.rect.y1 + (p.rect.y0 - bar.y0)));
    let response = ui.interact(egui_rect(top), egui::Id::new("window caption"), egui::Sense::CLICK | egui::Sense::DRAG);
    caption_action(&response, model.maximised, acts);
}

pub(crate) fn caption_action(response: &egui::Response, maximised: bool, acts: &mut Vec<Act>) {
    if response.drag_started_by(egui::PointerButton::Primary) {
        acts.push(Act::Window(WindowAsk::Drag));
    }
    if response.double_clicked() {
        acts.push(Act::Window(if maximised { WindowAsk::Restore } else { WindowAsk::Maximise }));
    }
}

fn view_step(frame: &mut Frame, model: &Model, factor: f64, around: Option<(f64, f64)>) {
    let Some(timeline) = &model.timeline else { return };
    let goal = frame.goal(timeline);
    let (hour, fraction) = around.unwrap_or_else(|| {
        let centre = f64::midpoint(goal.from, goal.to);
        if goal.shown(timeline.position) { (timeline.position, (timeline.position - goal.from) / goal.span()) } else { (centre, (centre - goal.from) / goal.span()) }
    });
    let next = goal.zoomed_at(hour, fraction, factor, timeline.extent, frame.least);
    frame.set_goal(timeline, next);
}

#[expect(clippy::too_many_arguments, reason = "one control's reaction reads the frame, layout, model and shell state and writes acts and look")]
fn act(ui: &mut egui::Ui, frame: &mut Frame, laid: &Laid, model: &Model, shown: &Shown<'_>, kit: &Kit, ctl: Ctl, response: &egui::Response, acts: &mut Vec<Act>, look: &mut Look) {
    let c = &kit.c;
    let ctx = ui.ctx().clone();
    let app_ref = shown.app;
    let clicked = response.clicked();
    match ctl {
        Ctl::Campaign => {
            if clicked {
                kit_ui::popover_toggle(&ctx, recording_details_id(), Some(response.id));
            }
            if kit_ui::popover_is_open(&ctx, recording_details_id()) {
                let notices = app_ref.campaigns().shown().map(|(recording, _)| recording.notices.as_slice()).unwrap_or_default();
                let chip = model.side.as_ref().and_then(|side| side.campaign.as_ref());
                let span = app_ref.campaigns().shown().and_then(|(recording, _)| {
                    let first = recording.branches.iter().map(|branch| branch.extent.first).min()?;
                    let last = recording.branches.iter().map(|branch| branch.extent.last).max()?;
                    Some(format!("{} to {}", widget_core::date::format_date_time(first), widget_core::date::format_date_time(last)))
                });
                let head = crate::chrome::DetailsHead { flag: chip.and_then(|chip| chip.flag.clone()), name: chip.map_or("", |chip| chip.title.as_str()), span };
                let kit = kit.compact();
                let c = &kit.c;
                let config = kit_ui::PopoverConfig::new(recording_details_id(), AnchorRect::of(response.rect), crate::chrome::RECORDING_DETAILS).align(kit_ui::PopoverAlign::Start).width(c.recording_details_width).padding(egui::Vec2::splat(c.widget_menu_pad)).opener(kit_ui::popover_opener(&ctx, recording_details_id()));
                let out = crate::menu::popover(&ctx, &kit, config, |m| {
                    let most = m.kit.c.picker_height;
                    m.scroll(recording_details_id().with("scroll"), most, |m| crate::chrome::recording_details_body(m, &head, notices, shown.recording.as_ref()));
                });
                if out.closed {
                    kit_ui::popover_close(&ctx, recording_details_id(), false);
                }
            }
        }
        Ctl::Map | Ctl::Simulator if clicked => {
            ctx.memory_mut(|memory| {
                if let Some(id) = memory.focused() {
                    memory.surrender_focus(id);
                }
            });
            set_sidebar_over(&ctx, false);
            app(acts, AppEvent::Go(if ctl == Ctl::Simulator { Location::Simulator } else { Location::Map }));
        }
        Ctl::Analytics if clicked => {
            let open = analytics_open(&ctx);
            ctx.data_mut(|data| data.insert_persisted(analytics_open_id(), !open));
        }
        Ctl::AddPage if clicked => app(acts, AppEvent::Pages(PagesEvent::AddPage)),
        Ctl::Page(at) => page(ui, frame, laid, model, kit, at, response, acts),
        Ctl::Archive if clicked => crate::chrome::set_archive(&ctx, !model.side.as_ref().is_some_and(|side| side.archive)),
        Ctl::AddRecording if clicked => acts.push(Act::PickRecording { replace_failed: None }),
        Ctl::Search if clicked => ctx.memory_mut(|memory| memory.request_focus(crate::chrome::search_id())),
        Ctl::Line(at) => library_line(ui, kit, model, at, response, acts, app_ref),
        Ctl::Pin(at) if clicked => {
            if let Some(LibLine::Row(row)) = model.side.as_ref().and_then(|side| side.library.get(at))
                && let Some(edit) = &row.edit
                && let (Some(pinned), Some(recording)) = (edit.pinned, &edit.recording)
            {
                app(acts, AppEvent::Note(app_state::session::NoteEdit::Pin(recording.clone(), edit.path.clone(), !pinned)));
            }
        }
        Ctl::Close(at) if clicked => {
            if let Some(LibLine::Row(row)) = model.side.as_ref().and_then(|side| side.library.get(at))
                && let Some((role, _)) = &row.close
            {
                app(acts, AppEvent::Campaign(*role, CampaignEvent::Close));
            }
        }
        Ctl::Settings if clicked => app(acts, AppEvent::Go(Location::Settings(Section::Folders))),
        #[cfg(windows)]
        Ctl::Recorder if clicked => acts.push(Act::OpenRecorder),
        Ctl::Rail => rail_input(ui, laid, kit, response, acts, app_ref),
        Ctl::Collapse if clicked && (model.narrow || sidebar_over(&ctx)) => toggle_sidebar_overlay(&ctx),
        Ctl::Collapse if clicked => acts.push(crate::chrome::sidebar_shown(app_ref, !model.bar.sidebar_shown)),
        Ctl::Scrim if clicked => crate::chrome::dismiss_archive(&ctx),
        Ctl::Country => {
            if clicked && let Some(header) = shown.header {
                kit_ui::popover_toggle(&ctx, crate::chrome::header_country_popover_id(header.role), Some(response.id));
            }
            if let Some(header) = shown.header {
                crate::chrome::country_popover(&ctx, kit, header, response.rect, acts);
            }
        }
        Ctl::History => {
            if clicked {
                kit_ui::popover_toggle(&ctx, history_id(), Some(response.id));
            }
            if kit_ui::popover_is_open(&ctx, history_id()) {
                crate::chrome::history_popover(&ctx, kit, app_ref, history_id(), AnchorRect::of(response.rect), acts);
            }
        }
        Ctl::Play if clicked => app(acts, AppEvent::Playback(PlaybackEvent::Toggle)),
        Ctl::Steps => steps(ui, kit, response, acts),
        Ctl::Speed => {
            let transport = model.bar.transport.as_ref();
            if clicked {
                kit_ui::popover_toggle(&ctx, speed_id(), Some(response.id));
            }
            if transport.is_some_and(|t| t.open) && kit_ui::popover_is_open(&ctx, speed_id()) {
                crate::popovers::speed_popover(&ctx, kit, app_ref.playback().speed(), app_ref.speed_surface().speed_name(), speed_id(), AnchorRect::of(response.rect), kit_ui::PopoverAlign::Centre, acts);
            } else if !transport.is_some_and(|t| t.open) && kit_ui::popover_is_open(&ctx, speed_id()) {
                kit_ui::popover_close(&ctx, speed_id(), false);
            }
        }
        Ctl::Edit if clicked => {
            app(acts, AppEvent::Pages(PagesEvent::Edit));
            hand_on(&ctx, Ctl::Done);
        }
        Ctl::Exporting if clicked => app(acts, AppEvent::Export(app_state::export::ExportEvent::Show)),
        Ctl::Agent if clicked => acts.push(Act::AgentStop),
        Ctl::Notices => {
            if clicked {
                kit_ui::popover_toggle(&ctx, notices_id(), Some(response.id));
            }
            if kit_ui::popover_is_open(&ctx, notices_id()) {
                crate::chrome::notices_popover(&ctx, kit, app_ref, notices_id(), AnchorRect::of(response.rect), acts);
            }
        }
        Ctl::ExportPage if clicked => app(acts, AppEvent::ExportOf(app_state::export::Target::Page(app_ref.pages().shown().clone()))),
        Ctl::AddWidget if clicked => app(acts, AppEvent::Pages(PagesEvent::Picker)),
        Ctl::ResetLayout if clicked => app(acts, AppEvent::Pages(PagesEvent::Reset)),
        Ctl::Discard if clicked => {
            app(acts, AppEvent::Pages(PagesEvent::Discard));
            hand_on(&ctx, Ctl::Edit);
        }
        Ctl::Done if clicked => {
            app(acts, AppEvent::Pages(PagesEvent::Done));
            hand_on(&ctx, Ctl::Edit);
        }
        Ctl::DoneMenu => {
            if clicked {
                kit_ui::popover_toggle(&ctx, done_menu_id(), Some(response.id));
            }
            if kit_ui::popover_is_open(&ctx, done_menu_id()) {
                done_menu(&ctx, kit, response.rect, acts);
            }
        }
        Ctl::More => {
            if clicked {
                kit_ui::popover_toggle(&ctx, more_id(), Some(response.id));
            }
            let aircraft = model.bar.aircraft.as_ref().filter(|_| laid.aircraft_folded);
            if let Some(chip) = aircraft {
                crate::details::aircraft::anchor_at(&ctx, response.rect, chip.open, response.id);
            }
            if kit_ui::popover_is_open(&ctx, more_id()) {
                more_menu(&ctx, kit, model, shown, (&laid.folded, aircraft), response, acts);
            }
        }
        Ctl::Aircraft => {
            crate::details::aircraft::anchor_at(&ctx, response.rect, model.bar.aircraft.as_ref().is_some_and(|chip| chip.open), response.id);
            if clicked {
                acts.push(Act::Aircraft(crate::details::aircraft::Action::Toggle));
            }
        }
        Ctl::ZoomOut if clicked => view_step(frame, model, f64::from(c.line_zoom_out_ratio), None),
        Ctl::ZoomIn if clicked => view_step(frame, model, f64::from(c.line_zoom_in_ratio), None),
        Ctl::Timeline => timeline(ui, frame, laid, model, kit, response, acts, look, false),
        Ctl::Date => date_chip(ui, frame, laid, model, kit, response, acts, look),
        Ctl::Tool(tool) => map_tool(ui, shown, tool, response, clicked, acts),
        Ctl::Minimise if clicked => acts.push(Act::Window(WindowAsk::Minimise)),
        Ctl::Maximise if clicked => acts.push(Act::Window(if model.maximised { WindowAsk::Restore } else { WindowAsk::Maximise })),
        Ctl::CloseWindow if clicked => app(acts, AppEvent::Leave(app_state::leaving::Leave::Close)),
        _ => {}
    }
}

fn steps(ui: &mut egui::Ui, kit: &Kit, response: &egui::Response, acts: &mut Vec<Act>) {
    use app_state::speeds::SpeedEvent;
    let c = &kit.c;
    if response.clicked()
        && let Some(at) = response.interact_pointer_pos()
    {
        response.request_focus();
        app(acts, AppEvent::Speeds(SpeedEvent::Level(step_column(c, response.rect, at.x))));
    }
    if response.has_focus() {
        ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
        for (key, _) in pressed_keys(ui) {
            let event = match key {
                egui::Key::ArrowRight => Some(SpeedEvent::Up),
                egui::Key::ArrowLeft => Some(SpeedEvent::Down),
                egui::Key::Home => Some(SpeedEvent::Level(1)),
                egui::Key::End => Some(SpeedEvent::Level(super::STEPS)),
                _ => None,
            };
            if let Some(event) = event {
                app(acts, AppEvent::Speeds(event));
            }
        }
    }
    if let Some(by) = crate::access::stepped(ui, response.id) {
        app(acts, AppEvent::Speeds(if by > 0 { SpeedEvent::Up } else { SpeedEvent::Down }));
    }
}

pub(crate) fn step_column(c: &scene_style::ChromeStyle, group: egui::Rect, x: f32) -> u8 {
    ((((x - group.left() - c.speed_group_pad_x) / c.speed_step_column).floor() as i32) + 1).clamp(1, i32::from(super::STEPS)) as u8
}

fn step_at(ctx: &egui::Context, c: &scene_style::ChromeStyle, response: &egui::Response) -> Option<u8> {
    ctx.pointer_hover_pos().filter(|_| response.hovered() || response.is_pointer_button_down_on()).map(|at| step_column(c, response.rect, at.x))
}

pub fn speed_keys_live(ctx: &egui::Context, laid: &Laid) -> bool {
    let Some(focused) = ctx.memory(|memory| memory.focused()) else { return true };
    match laid.controls().find(|(_, ctl, ..)| id_of(*ctl) == focused).map(|(_, ctl, ..)| ctl) {
        Some(Ctl::Timeline | Ctl::Date | Ctl::Steps | Ctl::ZoomIn | Ctl::ZoomOut) => true,
        Some(_) => false,
        None => egui::text_edit::TextEditState::load(ctx, focused).is_none(),
    }
}

fn done_menu(ctx: &egui::Context, kit: &Kit, anchor: egui::Rect, acts: &mut Vec<Act>) {
    use crate::components::{MenuItem, PopoverAlign, PopoverConfig};
    let id = done_menu_id();
    let kit = kit.compact();
    let config = PopoverConfig::new(id, AnchorRect::of(anchor), SAVE_OPTIONS).align(PopoverAlign::End).padding(egui::Vec2::splat(kit.c.widget_menu_pad)).opener(kit_ui::popover_opener(ctx, id));
    let out = crate::menu::popover(ctx, &kit, config, |m| {
        let ids = [id.with("save"), id.with("page")];
        let save = m.item_as(ids[0], &MenuItem::new(crate::arrange::SAVE_LAYOUT).reserve_icon_slot(false));
        let page = m.item_as(ids[1], &MenuItem::new(crate::arrange::SAVE_AS_PAGE).reserve_icon_slot(false));
        m.scope.autofocus(&save);
        for (response, how) in [(save, app_state::pages::SaveAs::Update), (page, app_state::pages::SaveAs::New)] {
            if response.clicked() {
                app(acts, AppEvent::Pages(PagesEvent::Save(how)));
                m.scope.close();
            }
        }
        kit_ui::menu_keys(&m.ctx(), &ids);
    });
    if out.closed {
        kit_ui::popover_close(ctx, id, false);
    }
}

fn more_menu(ctx: &egui::Context, kit: &Kit, model: &Model, shown: &Shown<'_>, (folded, aircraft): (&[Tool], Option<&super::AircraftChip>), opener: &egui::Response, acts: &mut Vec<Act>) {
    use crate::components::{MenuItem, PopoverAlign, PopoverConfig};
    let id = more_id();
    let kit = kit.compact();
    let config = PopoverConfig::new(id, AnchorRect::of(opener.rect), MORE_TOOLS).align(PopoverAlign::End).padding(egui::Vec2::splat(kit.c.widget_menu_pad)).opener(kit_ui::popover_opener(ctx, id));
    let mut gear = false;
    let out = crate::menu::popover(ctx, &kit, config, |m| {
        let mut ids: Vec<egui::Id> = folded.iter().map(|tool| id.with(*tool)).collect();
        ids.extend(aircraft.map(|_| id.with("aircraft")));
        for (at, &tool) in folded.iter().enumerate() {
            if at > 0 && folded[at - 1].group() != tool.group() {
                m.rule();
            }
            let selected = model.bar.tools.as_ref().is_some_and(|tools| tools.selected(tool));
            if tool == Tool::Mute {
                let muted = model.bar.tools.as_ref().is_some_and(|tools| tools.muted == Some(true));
                let flip = m.setting_row(crate::chrome::MUTE, crate::menu::build::Height::Row, |m| m.switch(ids[at], muted, crate::chrome::MUTE, chrome_controls::Availability::Open));
                if flip.to.is_some() {
                    run_tool(shown, tool, acts);
                }
                continue;
            }
            let label = if tool == Tool::PopOut && selected { crate::map::BRING_BACK } else if tool == Tool::Export { EXPORT_MAP_DIALOG } else { tool_name(tool) };
            let response = m.item_as(ids[at], &MenuItem::new(label).icon(super::tool_icon(tool)).checked(selected && matches!(tool, Tool::Camera(_) | Tool::Overlays)));
            if at == 0 {
                m.scope.autofocus(&response);
            }
            if response.clicked() {
                if tool == Tool::Settings {
                    gear = true;
                } else {
                    run_tool(shown, tool, acts);
                }
                m.scope.close();
            }
        }
        if let Some(chip) = aircraft {
            let response = m.item_as(id.with("aircraft"), &MenuItem::new(&chip.title).icon(crate::icons::Icon::Plane));
            if folded.is_empty() {
                m.scope.autofocus(&response);
            }
            if response.clicked() {
                acts.push(Act::Aircraft(crate::details::aircraft::Action::Toggle));
                m.scope.close();
            }
        }
        kit_ui::menu_keys(&m.ctx(), &ids);
    });
    if out.closed {
        kit_ui::popover_close(ctx, id, false);
    }
    if gear {
        ctx.data_mut(|data| data.insert_temp(gear_anchor_id(), opener.rect));
        kit_ui::popover_open(ctx, crate::map_gear::popover_id(), Some(opener.id));
    }
}

fn map_settings(ctx: &egui::Context, kit: &Kit, shown: &Shown<'_>, acts: &mut Vec<Act>) {
    let id = crate::map_gear::popover_id();
    if !kit_ui::popover_is_open(ctx, id) {
        return;
    }
    let Some(anchor) = ctx.data(|data| data.get_temp::<egui::Rect>(gear_anchor_id())) else { return };
    crate::map_gear::popover(ctx, kit, shown.app, &shown.map_inputs, id, AnchorRect::of(anchor), kit_ui::PopoverAlign::End, acts);
}

#[expect(clippy::too_many_arguments, reason = "a page row reads the frame, layout and model, and writes acts")]
fn page(ui: &mut egui::Ui, frame: &mut Frame, laid: &Laid, model: &Model, kit: &Kit, at: usize, row: &egui::Response, acts: &mut Vec<Act>) {
    let Some(side) = &model.side else { return };
    let Some(page) = side.pages.get(at) else { return };
    let ctx = ui.ctx().clone();
    let menu = page_menu_id();
    if row.clicked() {
        row.request_focus();
        set_sidebar_over(&ctx, false);
        app(acts, AppEvent::Go(Location::Analytics));
        if !page.current {
            app(acts, AppEvent::Pages(PagesEvent::Show(page.id.clone())));
        }
    }
    let mut anchor = None;
    if row.secondary_clicked() {
        anchor = Some(egui::Rect::from_min_size(row.interact_pointer_pos().unwrap_or(row.rect.left_bottom()), egui::Vec2::ZERO));
    }
    if row.has_focus() && !page.renaming {
        let (keyed, rename, up, down) = ui.input_mut(|input| {
            (
                input.consume_key(egui::Modifiers::SHIFT, egui::Key::F10),
                input.consume_key(egui::Modifiers::NONE, egui::Key::F2),
                input.consume_key(egui::Modifiers::ALT, egui::Key::ArrowUp),
                input.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown),
            )
        });
        if keyed {
            anchor = Some(row.rect);
        }
        if rename {
            app(acts, AppEvent::Pages(PagesEvent::BeginRename(page.id.clone())));
        }
        if up {
            app(acts, AppEvent::Pages(PagesEvent::MovePage(page.id.clone(), Shift::Up)));
        }
        if down {
            app(acts, AppEvent::Pages(PagesEvent::MovePage(page.id.clone(), Shift::Down)));
        }
        let moved = ui.input_mut(|input| [egui::Key::ArrowUp, egui::Key::ArrowDown, egui::Key::Home, egui::Key::End].into_iter().find(|key| input.consume_key(egui::Modifiers::NONE, *key)));
        if let Some(to) = moved.and_then(|key| page_step(at, side.pages.len(), key)) {
            reveal_page(frame, laid, &kit.c, to);
            ctx.memory_mut(|memory| {
                memory.move_focus(egui::FocusDirection::None);
                memory.request_focus(id_of(Ctl::Page(to)));
            });
        }
    }
    if let Some(anchor) = anchor {
        ctx.data_mut(|data| data.insert_temp(menu.with("page"), (page.id.clone(), anchor)));
        kit_ui::popover_open(&ctx, menu, Some(row.id));
    }
    if (row.dragged() || row.drag_stopped())
        && let (Some(pointer), Some((region, _))) = (ctx.pointer_interact_pos(), laid.pages)
    {
        let step = kit.c.nav_child_height + kit.c.side_nav_gap;
        let offset = frame.scroll.pages;
        let gap = (((pointer.y - region.y0 + offset - kit.c.nav_children_pad_top) / step).round().max(0.0) as usize).min(side.pages.len());
        let to = if gap > at { gap - 1 } else { gap };
        if row.drag_stopped() && to != at {
            app(acts, AppEvent::Pages(PagesEvent::MovePage(page.id.clone(), Shift::To(to))));
        } else if to != at {
            let y = region.y0 + kit.c.nav_children_pad_top + gap as f32 * step - offset - super::half(kit.c.side_nav_gap);
            ui.painter().hline(egui::Rangef::new(region.x0, region.x1), y, egui::Stroke::new(kit.c.focus_stroke, kit.ink(kit.c.focus_line)));
        }
    }
}

fn library_line(ui: &mut egui::Ui, kit: &Kit, model: &Model, at: usize, response: &egui::Response, acts: &mut Vec<Act>, app_ref: &app_state::app::App) {
    let Some(line) = model.side.as_ref().and_then(|side| side.library.get(at)) else { return };
    let enter = match line {
        LibLine::Row(row) => {
            if let Some(edit) = &row.edit {
                crate::library_controls::row_input(ui, response, edit, app_ref.edits().busy());
            }
            if let Some(upgrade) = row.upgrade {
                let mut tip = crate::chrome::UPGRADING_SAVE_FORMAT.to_owned();
                if let Some(progress) = upgrade.progress {
                    tip.push_str(&format!(" · {}", super::percentage(progress)));
                }
                if let Some(path) = &row.hover {
                    tip.push('\n');
                    tip.push_str(path);
                }
                let _ = kit_ui::on_hover_tooltip(response.clone(), kit, &tip, true);
            } else if let Some(hover) = &row.hover {
                let _ = kit_ui::on_hover_tooltip(response.clone(), kit, hover, true);
            }
            &row.enter
        }
        LibLine::Action(_, enter) => enter,
        LibLine::Note(text, reason) => {
            if let Some(reason) = reason.as_deref().and_then(|reason| chrome_controls::tip::adds(Some(text), reason)) {
                let _ = kit_ui::on_hover_tooltip(response.clone(), kit, reason, true);
            }
            return;
        }
    };
    if !response.clicked() {
        return;
    }
    if matches!(enter, Enter::Show(_) | Enter::Open(_)) {
        crate::chrome::dismiss_archive(ui.ctx());
    }
    match enter {
        Enter::Show(role) => app(acts, AppEvent::Show(*role)),
        Enter::Open(path) => app(acts, AppEvent::Open(path.clone())),
        Enter::Retry => app(acts, AppEvent::Library(app_state::library::LibraryEvent::Retry)),
        Enter::Refresh => app(acts, AppEvent::Library(app_state::library::LibraryEvent::Refresh)),
        Enter::PickFolder => acts.push(Act::PickFolder(crate::settings_page::Folder::Recordings)),
        Enter::Setup => app(acts, AppEvent::Go(Location::Settings(Section::Folders))),
        Enter::EditsRetry => app(acts, AppEvent::Edits(app_state::library::EditsEvent::Retry)),
        Enter::EditsDismiss => app(acts, AppEvent::Edits(app_state::library::EditsEvent::Dismiss)),
        Enter::Recover(role, failure) => acts.push(failure.act(*role)),
        Enter::Detail(detail) => acts.push(Act::ShowDetail((**detail).clone())),
    }
}

fn rail_input(ui: &mut egui::Ui, laid: &Laid, kit: &Kit, response: &egui::Response, acts: &mut Vec<Act>, app_ref: &app_state::app::App) {
    let Some(side) = laid.side else { return };
    let factor = app_ref.settings().value().typography.factor();
    let (least, most) = crate::chrome::sidebar_widths(factor);
    let grown = crate::chrome::sidebar_growth(factor);
    let commit = |acts: &mut Vec<Act>, wanted: f32| {
        let widths = app_state::settings::SIDEBAR_WIDTHS;
        let wanted = (wanted / grown).round().clamp(f32::from(*widths.start()), f32::from(*widths.end())) as u16;
        if wanted != app_ref.settings().value().sidebar.width {
            acts.push(crate::chrome::changed_settings(app_ref, |settings| settings.sidebar.width = wanted));
        }
    };
    if response.dragged()
        && let Some(at) = ui.input(|input| input.pointer.interact_pos())
    {
        ui.data_mut(|data| data.insert_temp(rail_drag_id(), (at.x - side.x0).clamp(least, most)));
    }
    if response.drag_stopped()
        && let Some(wanted) = ui.data_mut(|data| data.remove_temp::<f32>(rail_drag_id()))
    {
        commit(acts, wanted);
    }
    if response.double_clicked() {
        commit(acts, f32::from(app_state::settings::Settings::default().sidebar.width) * grown);
    }
    if response.clicked() {
        response.request_focus();
    }
    if response.has_focus() {
        ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
        let width = side.width();
        for (key, shift) in pressed_keys(ui) {
            let step = if shift { kit.c.rail_step_large } else { kit.c.rail_step };
            match key {
                egui::Key::ArrowLeft => commit(acts, width - step),
                egui::Key::ArrowRight => commit(acts, width + step),
                egui::Key::Home => commit(acts, least),
                egui::Key::End => commit(acts, most),
                _ => {}
            }
        }
    }
}

fn pressed_keys(ui: &egui::Ui) -> Vec<(egui::Key, bool)> {
    ui.input(|input| {
        input
            .events
            .iter()
            .filter_map(|event| match event {
                egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, modifiers.shift)),
                _ => None,
            })
            .collect()
    })
}

#[derive(Clone, Copy, Default)]
enum TimelineGrab {
    Playhead { offset: f64 },
    #[default]
    Overview,
}

pub(crate) fn scrub(response: &egui::Response, position: f64, target: Option<f64>, acts: &mut Vec<Act>) {
    if let Some(target) = target {
        if response.drag_started() {
            app(acts, AppEvent::Playback(PlaybackEvent::ScrubBegin(target)));
        } else if target != position {
            app(acts, AppEvent::Playback(PlaybackEvent::ScrubMove(target)));
        }
    }
    if response.drag_stopped() {
        app(acts, AppEvent::Playback(PlaybackEvent::ScrubEnd));
    }
}

#[expect(clippy::too_many_arguments, reason = "the timeline reads the frame, layout and model, and writes acts and look")]
fn timeline(ui: &mut egui::Ui, frame: &mut Frame, laid: &Laid, model: &Model, kit: &Kit, response: &egui::Response, acts: &mut Vec<Act>, look: &mut Look, chip: bool) {
    let (Some(timeline), Some(tl)) = (&model.timeline, laid.line) else { return };
    let c = &kit.c;
    if !timeline.enabled {
        return;
    }
    let view = frame.view(timeline);
    let geometry = Geometry::of(c, tl, view, timeline.position);
    let local = |x: f32| x - tl.x0;
    let hour_at = |x: f32| geometry.scale.hour(local(x));
    let pointer = ui.input(|input| input.pointer.interact_pos());
    let strip_y = tl.y0 + c.line_height - c.line_strip_inset - c.line_strip_height - c.line_strip_inset;
    let zoomed = view.span() < timeline.extent.span() * (1.0 - f64::from(c.line_edge_ratio));
    let overview_at = |at: egui::Pos2| !chip && zoomed && c.show_timeline_strip && at.y >= strip_y;
    let hover = ui.input(|input| input.pointer.hover_pos()).filter(|_| !chip && response.hovered());
    if response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if hover.is_some_and(overview_at) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    } else {
        look.line_hover = hover.map(|at| local(at.x));
    }
    let id = response.id.with(timeline.key);
    if response.drag_started_by(egui::PointerButton::Primary)
        && let Some(at) = ui.input(|input| input.pointer.press_origin()).or(pointer)
    {
        response.request_focus();
        let grab = if overview_at(at) {
            TimelineGrab::Overview
        } else {
            let offset = if chip { hour_at(at.x) - timeline.drawn } else { 0.0 };
            TimelineGrab::Playhead { offset }
        };
        ui.data_mut(|data| data.insert_temp(id, grab));
    }
    let grab = if response.drag_stopped() {
        ui.data_mut(|data| data.remove_temp::<TimelineGrab>(id))
    } else if response.dragged() {
        ui.data(|data| data.get_temp::<TimelineGrab>(id))
    } else {
        None
    };
    match (grab, pointer) {
        (Some(TimelineGrab::Overview), Some(at)) => {
            let whole = line::Scale { left: geometry.left, width: geometry.right - geometry.left, view: View::whole(timeline.extent) };
            let centre = whole.hour(local(at.x));
            let span = frame.goal(timeline).span();
            let reach = f64::midpoint(span, 0.0);
            frame.set_goal(timeline, View { from: centre - reach, to: centre + reach }.within(timeline.extent, frame.least));
            frame.view = frame.view.map(|(key, goal, _)| (key, goal, goal));
        }
        (Some(TimelineGrab::Playhead { offset }), pointer) => {
            look.scrubbing = true;
            let target = pointer.map(|at| (hour_at(at.x) - offset).clamp(timeline.extent.first, timeline.extent.last));
            scrub(response, timeline.position, target, acts);
        }
        _ => {}
    }
    if let Some(at) = hover {
        let (scroll, zoom) = ui.input(|input| (input.smooth_scroll_delta, input.zoom_delta()));
        let fraction = f64::from((local(at.x) - geometry.left) / (geometry.right - geometry.left).max(1.0));
        let hour = hour_at(at.x);
        let factor = if (zoom - 1.0).abs() > f32::EPSILON { f64::from(1.0 / zoom) } else { (-f64::from(scroll.y) / f64::from(c.line_wheel_span)).exp() };
        if (factor - 1.0).abs() > f64::from(f32::EPSILON) {
            view_step(frame, model, factor, Some((hour, fraction)));
        }
        if scroll.x.abs() > f32::EPSILON {
            let goal = frame.goal(timeline);
            let shift = -f64::from(scroll.x) / f64::from(geometry.right - geometry.left) * goal.span();
            frame.set_goal(timeline, View { from: goal.from + shift, to: goal.to + shift }.within(timeline.extent, frame.least));
        }
    }
    if !timeline.gaps.is_empty() {
        let list = ui.new_child(egui::UiBuilder::new().id_salt("recording gaps").max_rect(egui_rect(tl)));
        ui.ctx().accesskit_node_builder(list.unique_id(), |node| {
            node.set_role(Role::List);
            node.set_label(crate::chrome::RECORDING_GAPS);
        });
        for (at, &(first, last)) in timeline.gaps.iter().enumerate() {
            let (x0, x1) = (tl.x0 + geometry.scale.x(first), tl.x0 + geometry.scale.x(last));
            let rect = Rect::new(x0.min(x1 - c.line_mark_width), tl.y0, x1.max(x0 + c.line_mark_width), tl.y0 + c.line_base_y + c.line_base_y);
            let gap = list.interact(egui_rect(rect), egui::Id::new(("recording gap", at)), egui::Sense::hover());
            let text = format!("{} · {}–{}", crate::missing::RECORDING_GAP, widget_core::date::format_date_time(first.ceil() as i32), widget_core::date::format_date_time(last.floor() as i32));
            gap.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, text.as_str()));
            ui.ctx().accesskit_node_builder(gap.id, |node| node.set_role(Role::ListItem));
        }
    }
    if let Some(by) = crate::access::stepped(ui, response.id) {
        app(acts, AppEvent::Playback(PlaybackEvent::Step(if by > 0 { Step::HourOn } else { Step::HourBack })));
    }
    if response.has_focus() {
        ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
        for (key, _) in pressed_keys(ui) {
            let event = match key {
                egui::Key::ArrowLeft | egui::Key::ArrowDown => Some(PlaybackEvent::Step(Step::HourBack)),
                egui::Key::ArrowRight | egui::Key::ArrowUp => Some(PlaybackEvent::Step(Step::HourOn)),
                egui::Key::PageDown => Some(PlaybackEvent::Step(Step::DayBack)),
                egui::Key::PageUp => Some(PlaybackEvent::Step(Step::DayOn)),
                egui::Key::Home => Some(PlaybackEvent::Seek(timeline.extent.first as i32)),
                egui::Key::End => Some(PlaybackEvent::Seek(timeline.extent.last as i32)),
                _ => None,
            };
            if let Some(event) = event {
                app(acts, AppEvent::Playback(event));
            }
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "the date chip reads the frame, layout and model, and writes acts and look")]
fn date_chip(ui: &mut egui::Ui, frame: &mut Frame, laid: &Laid, model: &Model, kit: &Kit, response: &egui::Response, acts: &mut Vec<Act>, look: &mut Look) {
    let Some(line) = &model.timeline else { return };
    if !line.enabled {
        return;
    }
    if response.dragged() || response.drag_started() || response.drag_stopped() {
        timeline(ui, frame, laid, model, kit, response, acts, look, true);
        return;
    }
    let bounds = Some(crate::components::calendar::CalendarBounds::from_extent(playback_clock::Extent { first: line.extent.first as i32, last: line.extent.last as i32 }, &line.gaps.iter().map(|&(a, z)| (a.ceil() as i32, z.floor() as i32)).collect::<Vec<_>>()).with_loads(line.loads.iter().map(|&(at, _)| at as i32)));
    if let Some(hour) = crate::components::calendar::chip_picker(ui, kit, response, Some(line.position.floor() as i32), bounds.as_ref()) {
        app(acts, AppEvent::Playback(PlaybackEvent::Seek(hour)));
    }
}

fn map_tool(ui: &mut egui::Ui, shown: &Shown<'_>, tool: Tool, response: &egui::Response, clicked: bool, acts: &mut Vec<Act>) {
    let ctx = ui.ctx().clone();
    match tool {
        Tool::Settings => {
            let id = crate::map_gear::popover_id();
            if clicked {
                ctx.data_mut(|data| data.insert_temp(gear_anchor_id(), response.rect));
                kit_ui::popover_toggle(&ctx, id, Some(response.id));
            } else if kit_ui::popover_is_open(&ctx, id) && kit_ui::popover_opener(&ctx, id) == Some(response.id) {
                ctx.data_mut(|data| data.insert_temp(gear_anchor_id(), response.rect));
            }
        }
        _ if clicked => run_tool(shown, tool, acts),
        _ => {}
    }
}

fn run_tool(shown: &Shown<'_>, tool: Tool, acts: &mut Vec<Act>) {
    use app_state::map::{MapEvent, MapSurface, PopOutEvent};
    match tool {
        Tool::Settings => {}
        Tool::PopOut if shown.app.popout().open() || matches!(shown.app.popout().state(), app_state::map::Window::Opening { .. }) => app(acts, AppEvent::PopOut(PopOutEvent::Close)),
        Tool::PopOut => app(acts, AppEvent::PopOut(PopOutEvent::Open)),
        Tool::FullScreen => acts.push(Act::Window(WindowAsk::FullScreen(true))),
        Tool::Restart => app(acts, AppEvent::Map(MapSurface::PopOut, MapEvent::Retry)),
        Tool::Camera(at) => {
            if let (Some(app_state::map::MapView::Ready { camera, .. }), Some(option)) = (shown.map, crate::map_controls::MODES.get(at))
                && camera.mode != option.mode
            {
                app(acts, AppEvent::Map(MapSurface::Page, MapEvent::Camera(camera.with_mode(option.mode))));
            }
        }
        Tool::Overlays => {
            if let Some(app_state::map::MapView::Ready { camera, .. }) = shown.map {
                app(acts, AppEvent::Map(MapSurface::Page, MapEvent::Camera(camera.with_overlays(!camera.overlays))));
            }
        }
        Tool::Export => app(acts, AppEvent::ExportOf(app_state::export::Target::Map)),
        Tool::Mute => {
            let mut next = shown.app.settings().value().clone();
            next.map.muted = !next.map.muted;
            app(acts, AppEvent::Settings(next));
        }
    }
}

fn slots(ui: &mut egui::Ui, laid: &Laid, model: &Model, shown: &Shown<'_>, kit: &Kit, acts: &mut Vec<Act>, look: &mut Look) {
    let app_ref = shown.app;
    if laid.slot(Slot::Search).is_some() && ui.memory(|memory| memory.has_focus(crate::chrome::search_id())) {
        look.focused = Some(Ctl::Search);
    }
    if let Some(rect) = laid.slot(Slot::Update) {
        crate::update_entry::draw(ui, kit, egui_rect(rect), app_ref, acts);
    }
    for placed in &laid.items {
        match placed.kind {
            Kind::Slot(Slot::Rename(_)) => {
                ui.scope_builder(egui::UiBuilder::new().max_rect(egui_rect(placed.rect)).id_salt(("frame rename", placed.rect.y0.to_bits())), |ui| crate::library_controls::rename_field(ui, kit, acts));
            }
            Kind::Slot(Slot::PageName(_)) => page_name_field(ui, kit, app_ref, egui_rect(placed.rect), acts),
            _ => {}
        }
    }
    if let Some(header) = shown.header.filter(|_| model.side.is_some()) {
        crate::library_controls::menus(ui.ctx(), kit, app_ref, &header.list, acts);
    } else if model.side.is_some() {
        crate::library_controls::menus(ui.ctx(), kit, app_ref, &[], acts);
    }
}

pub fn page_name_id() -> egui::Id {
    egui::Id::new("sidebar page name")
}

fn page_name_field(ui: &mut egui::Ui, kit: &Kit, app_ref: &app_state::app::App, rect: egui::Rect, acts: &mut Vec<Act>) {
    let app_state::pages::PageTask::Renaming { label, .. } = app_ref.pages().task() else { return };
    let c = &kit.c;
    let mut text = label.clone();
    let id = page_name_id();
    let (enter, escape) = ui.input(|input| (input.key_pressed(egui::Key::Enter), input.key_pressed(egui::Key::Escape)));
    let field = ui.put(
        rect,
        egui::TextEdit::singleline(&mut text).id(id).frame(egui::Frame::NONE).font(kit.font(c.nav_child_current_font)).text_color(kit.ink(c.row_ink)).margin(egui::Margin::ZERO).vertical_align(egui::Align::Center).desired_width(rect.width()),
    );
    field.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, crate::popovers::RENAME_PAGE));
    if !field.has_focus() && !field.lost_focus() {
        field.request_focus();
    }
    if field.changed() {
        app(acts, AppEvent::Pages(PagesEvent::Name(text)));
    }
    if escape {
        app(acts, AppEvent::Pages(PagesEvent::Back));
    } else if enter && field.lost_focus() {
        app(acts, AppEvent::Pages(PagesEvent::Confirm));
    }
}

fn scroll(ui: &mut egui::Ui, kit: &Kit, frame: &mut Frame, laid: &Laid) {
    let c = &kit.c;
    let dt = ui.input(|input| input.stable_dt);
    let eps = scene_style::scroll_eps(ui.ctx().pixels_per_point());
    for (name, area, offset, target, started, step) in [
        ("page list", laid.pages, &mut frame.scroll.pages, &mut frame.scroll.pages_target, &mut frame.scroll.pages_started, c.nav_child_height + c.side_nav_gap),
        ("campaign list", laid.library, &mut frame.scroll.library, &mut frame.scroll.library_target, &mut frame.scroll.library_started, c.lib_row_height + c.lib_list_gap),
    ] {
        let Some((region, extent)) = area else {
            *target = *offset;
            *started = false;
            continue;
        };
        let end = (extent - region.height()).max(0.0);
        let mut smooth = widget_core::list::SmoothScroll { current: *offset, target: *target, started: *started };
        smooth.clamp(end);
        let Some(rail) = widget_core::list::Rail::down(region, smooth.current, end, &kit.frame) else {
            smooth.jump(0.0, end);
            *offset = smooth.current;
            *target = smooth.target;
            *started = smooth.started;
            continue;
        };
        let id = egui::Id::new(name);
        let hit = rail.track.with_x(region.x1, rail.track.x1);
        let response = ui.interact(egui_rect(hit), id, egui::Sense::DRAG).on_hover_cursor(egui::CursorIcon::Grab);
        if let Some(dragged) = kit_ui::rail_offset(&response, &rail, egui::Pos2::ZERO) {
            smooth.jump(dragged, end);
        } else if ui.rect_contains_pointer(egui_rect(region.with_x(region.x0, hit.x1))) {
            let (sm, dir) = ui.input(|input| kit_ui::wheel_split(input, step, region.height()));
            if sm.y.abs() > f32::EPSILON {
                smooth.add_smooth(-sm.y, end);
            }
            if dir.y.abs() > f32::EPSILON {
                smooth.add_direct(-dir.y, end);
            }
        }
        let moved = smooth.tick(dt, end, kit.reduced, eps);
        let changed = (smooth.current - *offset).abs() > f32::EPSILON || (smooth.target - *target).abs() > f32::EPSILON;
        *offset = smooth.current;
        *target = smooth.target;
        *started = smooth.started;
        if moved || changed || smooth.moving() {
            ui.ctx().request_repaint();
        }
    }
}

pub fn reveal_page(frame: &mut Frame, laid: &Laid, c: &scene_style::ChromeStyle, at: usize) -> bool {
    let Some((region, content)) = laid.pages else { return false };
    let top = c.nav_children_pad_top + at as f32 * (c.nav_child_height + c.side_nav_gap);
    let bottom = top + c.nav_child_height;
    let offset = frame.scroll.pages.clamp(0.0, (content - region.height()).max(0.0));
    let next = if top < offset { top } else if bottom > offset + region.height() { bottom - region.height() } else { offset };
    let moved = (next - frame.scroll.pages).abs() > f32::EPSILON;
    frame.scroll.pages = next;
    frame.scroll.pages_target = next;
    frame.scroll.pages_started = false;
    moved
}

use app_state::app::{AppEvent, Location, Section};
use app_state::pages::{PagesEvent, Shift};
use app_state::playback::{PlaybackEvent, Step};
use app_state::session::CampaignEvent;
use egui::accesskit::{Action, Role};
use scene_marks::Rect;

use super::layout::{Kind, Laid, Slot, rail};
use super::line::{self, View};
use super::paint::Geometry;
use super::{Ctl, Enter, Frame, LibLine, Look, Model, PageActions, Tool};
use crate::chrome::{Act, Shown, WindowAsk};
use crate::components::{self as kit_ui, AnchorRect, Kit};

pub const SEARCH_KEY: &str = "/";
pub const SHOW_SIDEBAR: &str = "Show Sidebar";
pub const ZOOM_IN: &str = "Zoom In";
pub const ZOOM_OUT: &str = "Zoom Out";
pub const ZOOM: &str = "Timeline Zoom";
pub const MINIMISE: &str = "Minimise";
pub const MAXIMISE: &str = "Maximise";
pub const RESTORE: &str = "Restore Down";
pub const CLOSE_WINDOW: &str = "Close";
pub const MAP_TOOLS: &str = "Map Tools";
pub const SIDEBAR: &str = "Sidebar";
pub const TOP_BAR: &str = "Top Bar";
pub const SHOW_PLAYHEAD: &str = "Go to Date";
pub const SWITCH_CAMPAIGN: &str = "Recording Details";
pub const SPEED: &str = "Playback Speed";
pub const EXPORT_PAGE: &str = "Export Page";
pub const EXPORT_MAP: &str = "Export Map";

pub fn egui_rect(r: Rect) -> egui::Rect {
    egui::Rect::from_min_max(egui::pos2(r.x0, r.y0), egui::pos2(r.x1, r.y1))
}

pub fn id_of(ctl: Ctl) -> egui::Id {
    egui::Id::new(("frame control", ctl))
}

pub fn recording_details_id() -> egui::Id {
    egui::Id::new("frame recording details")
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

fn name(model: &Model, laid: &Laid, ctl: Ctl, frame: &Frame) -> Named {
    let least = frame.least;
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
        Ctl::Analytics => Named::button(crate::chrome::ANALYTICS).with(|n| n.expanded = side.map(|side| side.analytics_open)),
        Ctl::AddPage => Named::button(crate::arrange::ADD_PAGE),
        Ctl::Page(at) => match side.and_then(|side| side.pages.get(at)) {
            Some(page) => Named::button(page.label.clone()).with(|n| {
                n.selected = Some(page.current);
                n.description = Some(format!("{} widgets", page.count));
            }),
            None => Named::button(String::new()),
        },
        Ctl::AddRecording => Named::button(crate::chrome::OPEN_RECORDING),
        Ctl::Search => Named::button(crate::chrome::SEARCH),
        Ctl::Line(at) => match side.and_then(|side| side.library.get(at)) {
            Some(LibLine::Row(row)) => Named::button(row.spoken.clone()).with(|n| n.selected = Some(row.current)),
            Some(LibLine::Action(label, _)) => Named::button(label.clone()),
            Some(LibLine::Note(text)) => Named::button(text.clone()).with(|n| n.role = Role::Label),
            None => Named::button(String::new()),
        },
        Ctl::Close(at) => match side.and_then(|side| side.library.get(at)) {
            Some(LibLine::Row(row)) => Named::button(row.close.as_ref().map(|(_, name)| name.clone()).unwrap_or_default()),
            _ => Named::button(String::new()),
        },
        Ctl::Retry(_) => Named::button(crate::chrome::TRY_AGAIN),
        Ctl::Settings => Named::button(crate::chrome::SETTINGS).with(|n| n.selected = side.map(|side| side.settings_current)),
        Ctl::Update => Named::button(String::new()),
        Ctl::Rail => Named::button(crate::chrome::RESIZE_SIDEBAR).with(|n| {
            n.role = Role::Splitter;
            n.numeric = laid.side.map(|side| (f64::from(side.width()), f64::from(crate::chrome::sidebar_widths().0), f64::from(crate::chrome::sidebar_widths().1)));
        }),
        Ctl::Collapse => Named::button(if bar.sidebar_shown { crate::chrome::HIDE_SIDEBAR } else if laid.peeking { crate::chrome::KEEP_SIDEBAR } else { SHOW_SIDEBAR }),
        Ctl::Country => match &bar.country {
            Some(chip) => Named::button(chip.spoken.clone()).with(|n| {
                n.role = Role::ComboBox;
                n.value = Some(chip.title.clone());
                n.expanded = Some(chip.open);
            }),
            None => Named::button(String::new()),
        },
        Ctl::History => Named::button(crate::chrome::HISTORY).with(|n| {
            n.role = Role::ComboBox;
            n.value = bar.history.clone();
        }),
        Ctl::Play => Named::button(if bar.transport.as_ref().is_some_and(|t| t.playing) { crate::chrome::PAUSE } else { crate::chrome::PLAY }),
        Ctl::Speed => Named::button(SPEED).with(|n| {
            n.role = Role::ComboBox;
            n.value = bar.transport.as_ref().map(|t| t.speed.clone());
            n.expanded = bar.transport.as_ref().map(|t| t.speed_open);
        }),
        Ctl::Edit => Named::button(crate::arrange::EDIT),
        Ctl::ExportPage => Named::button(EXPORT_PAGE),
        Ctl::AddWidget => Named::button(crate::arrange::ADD_WIDGET),
        Ctl::Done => Named::button(crate::arrange::DONE),
        Ctl::ZoomOut => Named::button(ZOOM_OUT),
        Ctl::ZoomIn => Named::button(ZOOM_IN),
        Ctl::Zoom => {
            let span = model.timeline.as_ref().map(|t| (frame.view(t).span(), t.extent));
            Named::button(ZOOM).with(|n| {
                n.role = Role::Slider;
                if let Some((span, extent)) = span {
                    n.value = Some(line::span_label(span));
                    n.numeric = Some((line::zoom_position(span, extent, least), 0.0, 1.0));
                }
            })
        }
        Ctl::Timeline => Named::button(crate::chrome::TIMELINE).with(|n| {
            n.role = Role::Slider;
            if let Some(t) = &model.timeline {
                n.value = Some(timeline_value(t));
                n.numeric = Some((t.position, t.extent.first, t.extent.last));
            }
        }),
        Ctl::Date => Named::button(SHOW_PLAYHEAD).with(|n| n.value = model.timeline.as_ref().and_then(date_value)),
        Ctl::Tool(Tool::Mute) if model.tools.as_ref().is_some_and(|tools| tools.muted == Some(true)) => Named::button(crate::chrome::UNMUTE),
        Ctl::Tool(tool) => Named::button(tool_name(tool)).with(|n| {
            if let (Tool::Camera(at), Some(tools)) = (tool, &model.tools) {
                n.selected = tools.camera.map(|(mode, _)| mode == at);
            }
        }),
        Ctl::Minimise => Named::button(MINIMISE),
        Ctl::Maximise => Named::button(if model.maximised { RESTORE } else { MAXIMISE }),
        Ctl::CloseWindow => Named::button(CLOSE_WINDOW),
    }
}

fn tool_name(tool: Tool) -> &'static str {
    match tool {
        Tool::Settings => crate::map_gear::MAP_SETTINGS,
        Tool::PopOut => crate::map::POP_OUT,
        Tool::NextMonitor => crate::map::NEXT_MONITOR,
        Tool::ClosePopOut => crate::map::CLOSE_POP_OUT,
        Tool::Restart => crate::map::RESTART,
        Tool::Camera(at) => crate::map_controls::MODES.get(at).map_or("", |mode| mode.label),
        Tool::Overlays => crate::map_controls::OVERLAYS,
        Tool::Export => EXPORT_MAP,
        Tool::Mute => crate::chrome::MUTE,
    }
}

pub fn timeline_value(timeline: &super::Timeline) -> String {
    let marks: Vec<(i32, i32, String, bool)> = timeline.marks.iter().map(|(a, z, text)| (*a as i32, *z as i32, text.clone(), false)).chain(timeline.gaps.iter().map(|&(a, z)| (a.ceil() as i32, z.floor() as i32, format!("{} · {}–{}", crate::missing::RECORDING_GAP, widget_core::date::format_date_time(a.ceil() as i32), widget_core::date::format_date_time(z.floor() as i32)), true))).collect();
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
    matches!(ctl, Ctl::Collapse | Ctl::AddPage | Ctl::AddRecording | Ctl::Close(_) | Ctl::Retry(_) | Ctl::Edit | Ctl::ExportPage | Ctl::ZoomIn | Ctl::ZoomOut | Ctl::Tool(_) | Ctl::Minimise | Ctl::Maximise | Ctl::CloseWindow | Ctl::Play)
}

fn sense(ctl: Ctl) -> egui::Sense {
    match ctl {
        Ctl::Timeline | Ctl::Zoom | Ctl::Rail | Ctl::Page(_) | Ctl::Date => egui::Sense::click_and_drag(),
        _ => egui::Sense::click(),
    }
}


pub struct Wiring<'w, 's> {
    pub kit: &'w Kit,
    pub shown: &'w Shown<'s>,
    pub model: &'w Model,
    pub search: &'w mut String,
    pub acts: &'w mut Vec<Act>,
}

fn app(acts: &mut Vec<Act>, event: AppEvent) {
    acts.push(Act::app(event));
}

pub fn interact(ui: &mut egui::Ui, frame: &mut Frame, w: Wiring<'_, '_>) {
    let Some(laid) = frame.laid.clone() else { return };
    let Wiring { kit, shown, model, search, acts } = w;
    let c = &kit.c;
    frame.least = f64::from(c.line_zoom_min_hours_count);
    let ctx = ui.ctx().clone();
    let mut look = Look { glow: std::mem::take(&mut frame.look.glow), ..Look::default() };
    let mut glowing = Vec::new();
    let pointer = ctx.pointer_hover_pos();
    window_edges(ui, model, &laid, c.caption_resize_edge, acts);
    caption_drag(ui, &laid, model, acts);
    let mut responses: Vec<(Ctl, egui::Response)> = Vec::new();
    let tools = laid.tools.map(|tools| {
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
    for (_, ctl, skin, rect, clip) in laid.controls() {
        let shown_rect = clip.map_or(rect, |clip| super::layout::intersect(rect, clip));
        if shown_rect.width() < 1.0 || shown_rect.height() < 1.0 {
            continue;
        }
        let owner = match (ctl, &tools) {
            (Ctl::Tool(Tool::Camera(_)), Some((_, camera, _))) => camera,
            (Ctl::Tool(Tool::Overlays), Some((.., overlays))) => overlays,
            (Ctl::Tool(_), Some((group, ..))) => group,
            _ => &*ui,
        };
        let response = owner.interact(egui_rect(shown_rect), id_of(ctl), sense(ctl));
        if skin.hover == super::layout::Hover::Glow {
            glowing.push(ctl);
        }
        responses.push((ctl, response));
    }
    for placed in &laid.items {
        if let Kind::Hidden(ctl) = placed.kind {
            let rect = placed.clip.map_or(placed.rect, |clip| super::layout::intersect(placed.rect, clip));
            if rect.width() >= 1.0 && rect.height() >= 1.0 {
                responses.push((ctl, ui.interact(egui_rect(rect), id_of(ctl), egui::Sense::click())));
            }
        }
    }
    if let (Some(timeline), Some(tl)) = (&model.timeline, laid.line) {
        let geometry = Geometry::of(c, tl, frame.view(timeline), timeline.position);
        let knob = geometry.knob_rect(c, tl, 1.0);
        responses.push((Ctl::Date, ui.interact(egui_rect(knob), id_of(Ctl::Date), sense(Ctl::Date))));
    }
    if let Some(rail) = rail(&laid, c.rail_width) {
        responses.push((Ctl::Rail, ui.interact(egui_rect(rail), id_of(Ctl::Rail), sense(Ctl::Rail)).on_hover_cursor(egui::CursorIcon::ResizeHorizontal)));
    }
    for (ctl, response) in &responses {
        if response.hovered() {
            look.hovered = Some(*ctl);
        }
        if response.is_pointer_button_down_on() {
            look.pressed = Some(*ctl);
        }
        if response.has_focus() && kit_ui::keyboard_led(&ctx) {
            look.focused = Some(*ctl);
        }
        if *ctl == Ctl::Search {
            ctx.accesskit_node_builder(response.id, |node| node.set_role(Role::GenericContainer));
            continue;
        }
        let named = name(model, &laid, *ctl, frame);
        let enabled = enabled(model, *ctl);
        response.widget_info(|| {
            let mut info = egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, named.label.as_str());
            info.selected = named.selected;
            info
        });
        ctx.accesskit_node_builder(response.id, |node| {
            node.set_role(named.role);
            node.set_label(named.label.as_str());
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
                node.add_action(Action::Increment);
                node.add_action(Action::Decrement);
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
        let tip = tooltip(ctl).then(|| name(model, &laid, ctl, frame).label);
        let response = match tip {
            Some(tip) if !tip.is_empty() && enabled(model, ctl) => kit_ui::on_hover_tooltip(response, kit, &tip, true),
            _ => response,
        };
        if matches!(ctl, Ctl::Close(_) | Ctl::Retry(_)) && response.hovered() {
            hover_owner = Some(ctl);
        }
        act(ui, frame, &laid, model, shown, kit, ctl, &response, acts, &mut look);
    }
    if let Some(Ctl::Close(at) | Ctl::Retry(at)) = hover_owner {
        look.hovered = Some(Ctl::Line(at));
    }
    slots(ui, frame, &laid, model, shown, kit, search, acts, &mut look);
    scroll(ui, frame, &laid);
    let rate = if kit.reduced { 1.0 } else { (ctx.input(|input| input.stable_dt) / std::time::Duration::from_millis(u64::from(c.side_glow_ms)).as_secs_f32().max(f32::EPSILON)).max(0.0) };
    if look.step_glow(&glowing, rate) {
        ctx.request_repaint();
    }
    frame.look = look;
}

fn enabled(model: &Model, ctl: Ctl) -> bool {
    let transport = model.bar.transport.as_ref();
    match ctl {
        Ctl::Play => transport.is_some_and(|t| t.can_play),
        Ctl::Speed => transport.is_some_and(|t| t.open),
        Ctl::ZoomIn | Ctl::ZoomOut | Ctl::Zoom | Ctl::Timeline | Ctl::Date => model.timeline.as_ref().is_some_and(|t| t.enabled),
        _ => true,
    }
}

fn window_edges(ui: &mut egui::Ui, model: &Model, laid: &Laid, c_edge: f32, acts: &mut Vec<Act>) {
    if model.maximised {
        return;
    }
    let (w, h) = laid.size;
    let e = c_edge;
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
        let response = ui.interact(egui_rect(rect), egui::Id::new(("window edge", format!("{direction:?}"))), egui::Sense::drag()).on_hover_cursor(cursor);
        if response.drag_started() {
            acts.push(Act::Window(WindowAsk::Resize(direction)));
        }
    }
}

fn caption_drag(ui: &mut egui::Ui, laid: &Laid, model: &Model, acts: &mut Vec<Act>) {
    let bar = laid.bar;
    let top = Rect::new(bar.x0, bar.y0, bar.x1, bar.y0 + laid.find(Ctl::Collapse).map_or(bar.height(), |p| p.rect.y1 + (p.rect.y0 - bar.y0)));
    let response = ui.interact(egui_rect(top), egui::Id::new("window caption"), egui::Sense::click_and_drag());
    if response.drag_started() {
        acts.push(Act::Window(WindowAsk::Drag));
    }
    if response.double_clicked() {
        acts.push(Act::Window(if model.maximised { WindowAsk::Restore } else { WindowAsk::Maximise }));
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
    let clicked = response.clicked() && enabled(model, ctl);
    match ctl {
        Ctl::Campaign => {
            if clicked {
                kit_ui::popover_toggle(&ctx, recording_details_id(), Some(response.id));
            }
            if kit_ui::popover_is_open(&ctx, recording_details_id()) {
                let notices = app_ref.campaigns().shown().map(|(recording, _)| recording.notices.as_slice()).unwrap_or_default();
                let config = kit_ui::PopoverConfig::new(recording_details_id(), AnchorRect::of(response.rect), crate::chrome::RECORDING_DETAILS).align(kit_ui::PopoverAlign::Start).width(c.notice_max_width).opener(kit_ui::popover_opener(&ctx, recording_details_id()));
                let out = kit_ui::popover(&ctx, kit, config, |ui, _, kit| crate::chrome::recording_details_body(ui, kit, notices, shown.recording));
                if out.closed {
                    kit_ui::popover_close(&ctx, recording_details_id(), false);
                }
            }
        }
        Ctl::Map if clicked => app(acts, AppEvent::Go(Location::Map)),
        Ctl::Analytics if clicked => {
            let open = analytics_open(&ctx);
            ctx.data_mut(|data| data.insert_persisted(analytics_open_id(), !open));
        }
        Ctl::AddPage if clicked => app(acts, AppEvent::Pages(PagesEvent::AddPage)),
        Ctl::Page(at) => page(ui, frame, laid, (model, app_ref), kit, at, response, acts),
        Ctl::AddRecording if clicked => acts.push(Act::PickRecording),
        Ctl::Search if clicked => ctx.memory_mut(|memory| memory.request_focus(crate::chrome::search_id())),
        Ctl::Line(at) => library_line(ui, model, at, response, acts, app_ref),
        Ctl::Close(at) if clicked => {
            if let Some(LibLine::Row(row)) = model.side.as_ref().and_then(|side| side.library.get(at))
                && let Some((role, _)) = &row.close
            {
                app(acts, AppEvent::Campaign(*role, CampaignEvent::Close));
            }
        }
        Ctl::Retry(at) if clicked => {
            if let Some(LibLine::Row(row)) = model.side.as_ref().and_then(|side| side.library.get(at))
                && let Some(role) = row.retry
            {
                app(acts, AppEvent::Campaign(role, CampaignEvent::Retry));
            }
        }
        Ctl::Settings if clicked => app(acts, AppEvent::Go(Location::Settings(Section::Folders))),
        Ctl::Rail => rail_input(ui, laid, kit, response, acts, app_ref),
        Ctl::Collapse if clicked => acts.push(crate::chrome::sidebar_shown(app_ref, !model.bar.sidebar_shown)),
        Ctl::Country => {
            if clicked && let Some(header) = shown.header {
                kit_ui::popover_toggle(&ctx, crate::chrome::header_country_popover_id(header.role), Some(response.id));
            }
            if let Some(header) = shown.header {
                crate::chrome::country_popover(&ctx, kit, header, shown.country_flags, response.rect, acts);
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
        Ctl::Speed => {
            let transport = model.bar.transport.as_ref();
            if clicked {
                kit_ui::popover_toggle(&ctx, speed_id(), Some(response.id));
            }
            if transport.is_some_and(|t| t.open) && kit_ui::popover_is_open(&ctx, speed_id()) {
                crate::popovers::speed_popover(&ctx, kit, app_ref.playback().speed(), speed_id(), AnchorRect::of(response.rect), acts);
            } else if !transport.is_some_and(|t| t.open) && kit_ui::popover_is_open(&ctx, speed_id()) {
                kit_ui::popover_close(&ctx, speed_id(), false);
            }
        }
        Ctl::Edit if clicked => app(acts, AppEvent::Pages(PagesEvent::Edit)),
        Ctl::ExportPage if clicked => app(acts, AppEvent::ExportOf(app_state::export::Target::Page(app_ref.pages().shown().clone()))),
        Ctl::AddWidget if clicked => app(acts, AppEvent::Pages(PagesEvent::Picker)),
        Ctl::Done if clicked => app(acts, AppEvent::Pages(PagesEvent::Done)),
        Ctl::ZoomOut if clicked => view_step(frame, model, f64::from(c.line_zoom_out_ratio), None),
        Ctl::ZoomIn if clicked => view_step(frame, model, f64::from(c.line_zoom_in_ratio), None),
        Ctl::Zoom => zoom_slider(ui, frame, model, kit, response),
        Ctl::Timeline => timeline(ui, frame, laid, model, kit, response, acts, look),
        Ctl::Date => date_chip(ui, frame, laid, model, kit, response, acts, look),
        Ctl::Tool(tool) => map_tool(ui, model, shown, kit, tool, response, clicked, acts),
        Ctl::Minimise if clicked => acts.push(Act::Window(WindowAsk::Minimise)),
        Ctl::Maximise if clicked => acts.push(Act::Window(if model.maximised { WindowAsk::Restore } else { WindowAsk::Maximise })),
        Ctl::CloseWindow if clicked => app(acts, AppEvent::Leave(app_state::leaving::Leave::Close)),
        _ => {}
    }
    let _ = model.bar.page_actions == PageActions::None;
}

#[expect(clippy::too_many_arguments, reason = "a page row reads the frame, layout and model, and writes acts")]
fn page(ui: &mut egui::Ui, frame: &mut Frame, laid: &Laid, (model, app_ref): (&Model, &app_state::app::App), kit: &Kit, at: usize, row: &egui::Response, acts: &mut Vec<Act>) {
    let Some(side) = &model.side else { return };
    let Some(page) = side.pages.get(at) else { return };
    let ctx = ui.ctx().clone();
    let menu = page_menu_id();
    if row.clicked() {
        row.request_focus();
        app(acts, AppEvent::Go(Location::Analytics));
        if !page.current {
            app(acts, AppEvent::Pages(PagesEvent::Show(page.id.clone())));
        }
    }
    let mut anchor = None;
    if row.secondary_clicked() {
        anchor = Some(egui::Rect::from_min_size(row.interact_pointer_pos().unwrap_or(row.rect.left_bottom()), egui::Vec2::ZERO));
    }
    if row.has_focus() {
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
            ui.painter().hline(egui::Rangef::new(region.x0 + kit.c.nav_child_indent, region.x1), y, egui::Stroke::new(kit.c.focus_stroke, kit.ink(kit.c.focus_line)));
        }
    }
    if at + 1 == side.pages.len()
        && kit_ui::popover_is_open(&ctx, menu)
        && let Some((shown, anchor)) = ctx.data(|data| data.get_temp::<(app_state::layout::PageId, egui::Rect)>(menu.with("page")))
    {
        crate::popovers::page_actions(&ctx, kit, app_ref, &shown, menu, AnchorRect::of(anchor), acts);
    }
}

fn library_line(ui: &mut egui::Ui, model: &Model, at: usize, response: &egui::Response, acts: &mut Vec<Act>, app_ref: &app_state::app::App) {
    let Some(line) = model.side.as_ref().and_then(|side| side.library.get(at)) else { return };
    let enter = match line {
        LibLine::Row(row) => {
            if let Some(edit) = &row.edit {
                crate::library_controls::row_input(ui, response, edit, app_ref.edits().busy());
            }
            if let Some(hover) = &row.hover {
                let _ = response.clone().on_hover_text(hover.as_str());
            }
            &row.enter
        }
        LibLine::Action(_, enter) => enter,
        LibLine::Note(text) => {
            let _ = response.clone().on_hover_text(text.as_str());
            return;
        }
    };
    if !response.clicked() {
        return;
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
        Enter::More => ui.ctx().data_mut(|data| {
            let shelf = data.get_temp::<usize>(crate::chrome::shelf_id()).unwrap_or(app_state::library::FIRST_SHELF);
            data.insert_temp(crate::chrome::shelf_id(), shelf + app_state::library::MORE_SHELF);
        }),
    }
}

fn rail_input(ui: &mut egui::Ui, laid: &Laid, kit: &Kit, response: &egui::Response, acts: &mut Vec<Act>, app_ref: &app_state::app::App) {
    let Some(side) = laid.side else { return };
    let (least, most) = crate::chrome::sidebar_widths();
    let commit = |acts: &mut Vec<Act>, wanted: f32| {
        let wanted = wanted.clamp(least, most).round() as u16;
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
        commit(acts, f32::from(app_state::settings::Settings::default().sidebar.width));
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

fn zoom_slider(ui: &mut egui::Ui, frame: &mut Frame, model: &Model, kit: &Kit, response: &egui::Response) {
    let Some(timeline) = &model.timeline else { return };
    if !timeline.enabled {
        return;
    }
    let rect = response.rect;
    if (response.dragged() || response.clicked())
        && let Some(at) = ui.input(|input| input.pointer.interact_pos())
    {
        let position = f64::from(((at.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0));
        let span = line::span_at(position, timeline.extent, frame.least);
        let goal = frame.goal(timeline).spanning(span, timeline.position, f64::from(kit.c.line_zoom_anchor_ratio), timeline.extent, frame.least);
        frame.set_goal(timeline, goal);
        response.request_focus();
    }
    let step = |frame: &mut Frame, by: f64| {
        let goal = frame.goal(timeline);
        let position = (line::zoom_position(goal.span(), timeline.extent, frame.least) + by).clamp(0.0, 1.0);
        let span = line::span_at(position, timeline.extent, frame.least);
        let next = goal.spanning(span, timeline.position, f64::from(kit.c.line_zoom_anchor_ratio), timeline.extent, frame.least);
        frame.set_goal(timeline, next);
    };
    let by = f64::from(kit.c.line_zoom_step_ratio);
    if let Some(stepped) = crate::access::stepped(ui, response.id) {
        step(frame, f64::from(stepped) * by);
    }
    if response.has_focus() {
        ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
        for (key, _) in pressed_keys(ui) {
            match key {
                egui::Key::ArrowRight | egui::Key::ArrowUp => step(frame, by),
                egui::Key::ArrowLeft | egui::Key::ArrowDown => step(frame, -by),
                egui::Key::Home => step(frame, -1.0),
                egui::Key::End => step(frame, 1.0),
                _ => {}
            }
        }
    }
}

fn scrub_state() -> egui::Id {
    egui::Id::new("frame scrub grab")
}

#[expect(clippy::too_many_arguments, reason = "the timeline reads the frame, layout and model, and writes acts and look")]
fn timeline(ui: &mut egui::Ui, frame: &mut Frame, laid: &Laid, model: &Model, kit: &Kit, response: &egui::Response, acts: &mut Vec<Act>, look: &mut Look) {
    let (Some(timeline), Some(tl)) = (&model.timeline, laid.line) else { return };
    let c = &kit.c;
    if !timeline.enabled {
        return;
    }
    let view = frame.view(timeline);
    let geometry = Geometry::of(c, tl, view, timeline.position);
    let local = |x: f32| x - tl.x0;
    let hour_at = |x: f32| geometry.scale.hour(local(x)).clamp(timeline.extent.first, timeline.extent.last);
    let pointer = ui.input(|input| input.pointer.interact_pos());
    let hover = ui.input(|input| input.pointer.hover_pos()).filter(|_| response.hovered() || response.dragged());
    look.line_hover = hover.map(|at| local(at.x));
    let strip_y = tl.y0 + c.line_height - c.line_strip_inset - c.line_strip_height - c.line_strip_inset;
    let zoomed = view.span() < timeline.extent.span() * (1.0 - f64::from(c.line_edge_ratio));
    if response.drag_started()
        && let Some(at) = pointer
    {
        response.request_focus();
        if zoomed && at.y >= strip_y {
            ui.ctx().data_mut(|data| data.insert_temp(scrub_state(), (f64::NAN, true)));
        } else {
            let grip = (local(at.x) - geometry.playhead).abs() < c.line_knob_clear;
            let grab = if grip { hour_at(at.x) - timeline.position } else { 0.0 };
            ui.ctx().data_mut(|data| data.insert_temp(scrub_state(), (grab, false)));
            app(acts, AppEvent::Playback(PlaybackEvent::ScrubBegin((hour_at(at.x) - grab).clamp(timeline.extent.first, timeline.extent.last))));
        }
    }
    let state = ui.ctx().data(|data| data.get_temp::<(f64, bool)>(scrub_state()));
    if let (Some((grab, strip)), Some(at)) = (state, pointer) {
        if strip {
            let whole = line::Scale { left: geometry.left, width: geometry.right - geometry.left, view: View::whole(timeline.extent) };
            let centre = whole.hour(local(at.x));
            let span = frame.goal(timeline).span();
            let reach = f64::midpoint(span, 0.0);
            frame.set_goal(timeline, View { from: centre - reach, to: centre + reach }.within(timeline.extent, frame.least));
            frame.view = frame.view.map(|(key, goal, _)| (key, goal, goal));
        } else if response.dragged() || response.drag_stopped() {
            let target = (hour_at(at.x) - grab).clamp(timeline.extent.first, timeline.extent.last);
            look.scrubbing = true;
            if (target - timeline.position).abs() > 0.0 || response.drag_stopped() {
                app(acts, AppEvent::Playback(PlaybackEvent::ScrubMove(target)));
            }
            if response.drag_stopped() {
                app(acts, AppEvent::Playback(PlaybackEvent::ScrubEnd));
            }
        }
    }
    if response.drag_stopped() {
        ui.ctx().data_mut(|data| data.remove_temp::<(f64, bool)>(scrub_state()));
    }
    if response.clicked()
        && let Some(at) = pointer
        && at.y < strip_y
    {
        response.request_focus();
        app(acts, AppEvent::Playback(PlaybackEvent::Seek(hour_at(at.x).round() as i32)));
    }
    if response.hovered() {
        let (scroll, zoom) = ui.input(|input| (input.smooth_scroll_delta, input.zoom_delta()));
        if let Some(at) = hover {
            let fraction = f64::from((local(at.x) - geometry.left) / (geometry.right - geometry.left).max(1.0));
            let hour = geometry.scale.hour(local(at.x));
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
    let Some(timeline) = &model.timeline else { return };
    if !timeline.enabled {
        return;
    }
    if response.dragged() || response.drag_started() || response.drag_stopped() {
        timeline_from_chip(ui, frame, laid, model, kit, response, acts, look);
        return;
    }
    let bounds = Some(crate::components::calendar::CalendarBounds::from_extent(playback_clock::Extent { first: timeline.extent.first as i32, last: timeline.extent.last as i32 }, &timeline.gaps.iter().map(|&(a, z)| (a as i32, z as i32)).collect::<Vec<_>>()));
    if let Some(hour) = crate::components::calendar::chip_picker(ui, kit, response, Some(timeline.position.floor() as i32), bounds.as_ref()) {
        app(acts, AppEvent::Playback(PlaybackEvent::Seek(hour)));
    }
}

#[expect(clippy::too_many_arguments, reason = "dragging the chip scrubs the timeline, with the timeline's own inputs")]
fn timeline_from_chip(ui: &mut egui::Ui, frame: &mut Frame, laid: &Laid, model: &Model, kit: &Kit, response: &egui::Response, acts: &mut Vec<Act>, look: &mut Look) {
    timeline(ui, frame, laid, model, kit, response, acts, look);
}

#[expect(clippy::too_many_arguments, reason = "a map tool reads the model and shell state and writes acts")]
fn map_tool(ui: &mut egui::Ui, model: &Model, shown: &Shown<'_>, kit: &Kit, tool: Tool, response: &egui::Response, clicked: bool, acts: &mut Vec<Act>) {
    use app_state::map::{MapEvent, MapSurface, PopOutEvent};
    let ctx = ui.ctx().clone();
    match tool {
        Tool::Settings => {
            let id = crate::map_gear::popover_id();
            if clicked {
                kit_ui::popover_toggle(&ctx, id, Some(response.id));
            }
            if kit_ui::popover_is_open(&ctx, id) {
                crate::map_gear::popover(&ctx, kit, shown.app, &shown.map_inputs, id, AnchorRect::of(response.rect), acts);
            }
        }
        _ if !clicked => {}
        Tool::PopOut => app(acts, AppEvent::PopOut(PopOutEvent::Open)),
        Tool::NextMonitor => app(acts, AppEvent::PopOut(PopOutEvent::NextMonitor)),
        Tool::ClosePopOut => app(acts, AppEvent::PopOut(PopOutEvent::Close)),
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
    let _ = model;
}

#[expect(clippy::too_many_arguments, reason = "the egui slots inside the chrome take the frame, layout and the shell's state")]
fn slots(ui: &mut egui::Ui, frame: &mut Frame, laid: &Laid, model: &Model, shown: &Shown<'_>, kit: &Kit, search: &mut String, acts: &mut Vec<Act>, look: &mut Look) {
    let app_ref = shown.app;
    if let Some(rect) = laid.slot(Slot::Search) {
        crate::chrome::search_slot(ui, kit, egui_rect(rect), app_ref, search, acts);
        if ui.memory(|memory| memory.has_focus(crate::chrome::search_id())) {
            look.focused = Some(Ctl::Search);
        }
    }
    if let Some(rect) = laid.slot(Slot::SettingsNav) {
        ui.scope_builder(egui::UiBuilder::new().max_rect(egui_rect(rect)).layout(egui::Layout::top_down(egui::Align::Min)).id_salt("frame settings nav"), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            crate::settings_page::nav(ui, kit, app_ref, acts);
        });
    }
    if let Some(rect) = laid.slot(Slot::Update) {
        crate::update_entry::draw(ui, kit, egui_rect(rect), app_ref, acts);
    }
    for placed in &laid.items {
        if let Kind::Slot(Slot::Rename(_)) = placed.kind {
            ui.scope_builder(egui::UiBuilder::new().max_rect(egui_rect(placed.rect)).id_salt(("frame rename", placed.rect.y0.to_bits())), |ui| crate::library_controls::rename_field(ui, kit, acts));
        }
    }
    let stub = laid.slot(Slot::Stub).unwrap_or_else(|| {
        let right = laid.find(Ctl::ZoomOut).map_or(laid.bar.x1, |zoom| zoom.rect.x0);
        Rect::new(right, laid.bar.y0, right, laid.bar.y0 + kit.c.bar_row_height + kit.c.bar_pad_top)
    });
    let used = ui.scope_builder(egui::UiBuilder::new().max_rect(egui_rect(stub)).layout(egui::Layout::right_to_left(egui::Align::Center)).id_salt("frame stub"), |ui| {
        ui.spacing_mut().item_spacing.x = kit.c.header_gap;
        crate::chrome::stub_tools(ui, kit, shown, model, acts);
        ui.min_rect().width()
    });
    let width = if used.inner.is_finite() { used.inner.max(0.0) } else { 0.0 };
    if (width - frame.stub).abs() >= 1.0 {
        frame.stub = width;
        ui.ctx().request_repaint();
    }
    if let Some(header) = shown.header.filter(|_| model.side.is_some()) {
        crate::library_controls::menus(ui.ctx(), kit, app_ref, &header.list, shown.country_flags, acts);
    } else if model.side.is_some() {
        crate::library_controls::menus(ui.ctx(), kit, app_ref, &[], shown.country_flags, acts);
    }
}

fn scroll(ui: &mut egui::Ui, frame: &mut Frame, laid: &Laid) {
    let Some(at) = ui.ctx().pointer_hover_pos() else { return };
    let delta = ui.input(|input| input.smooth_scroll_delta.y);
    if delta.abs() < f32::EPSILON {
        return;
    }
    if let Some((region, content)) = laid.pages
        && super::contains(region, at.x, at.y)
    {
        frame.scroll.pages = (frame.scroll.pages - delta).clamp(0.0, (content - region.height()).max(0.0));
        ui.ctx().request_repaint();
    }
    if let Some((region, content)) = laid.library
        && super::contains(region, at.x, at.y)
    {
        frame.scroll.library = (frame.scroll.library - delta).clamp(0.0, (content - region.height()).max(0.0));
        ui.ctx().request_repaint();
    }
}

pub fn keep_shown(frame: &mut Frame, laid: &Laid, ctl: Ctl) {
    let Some(rect) = laid.rect_of(ctl).or_else(|| laid.find(ctl).map(|p| p.rect)) else { return };
    match ctl {
        Ctl::Page(_) => {
            if let Some((region, _)) = laid.pages {
                if rect.y0 < region.y0 {
                    frame.scroll.pages -= region.y0 - rect.y0;
                } else if rect.y1 > region.y1 {
                    frame.scroll.pages += rect.y1 - region.y1;
                }
            }
        }
        Ctl::Line(_) => {
            if let Some((region, _)) = laid.library {
                if rect.y0 < region.y0 {
                    frame.scroll.library -= region.y0 - rect.y0;
                } else if rect.y1 > region.y1 {
                    frame.scroll.library += rect.y1 - region.y1;
                }
            }
        }
        _ => {}
    }
}

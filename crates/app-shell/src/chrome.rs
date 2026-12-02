use std::collections::BTreeMap;
use std::sync::Arc;

use app_state::app::{App, AppEvent, Location};
use app_state::layout::{PageId, ViewRef};
use app_state::library::{LibraryEvent, Listing};
use app_state::pages::PagesEvent;
use app_state::playback::{PlaybackEvent, Speed, Step};
use app_state::session::{Branch, Campaign, CampaignEvent, Evidence, Join, Notice, Role};
use egui::{Align, Layout};
use scene_style::{FamilyStyles, SpaceRole, Tokens, TypeRole};

use crate::arrange::Spot;
use crate::components::{self as kit_ui, Kind, Kit, Mark, Severity, Size};

pub const SEARCH: &str = "Find a campaign";
pub const TIMELINE: &str = "Campaign timeline";
pub const NO_CAMPAIGN: &str = "No campaign open";
pub const NO_CAMPAIGN_DETAIL: &str = "Choose a campaign from the library in the sidebar to explore it hour by hour.";
pub const OPENING: &str = "Opening the campaign";
pub const OPENING_DETAIL: &str = "The map appears here as soon as it’s ready.";
pub const TRY_AGAIN: &str = "Try again";
pub const DISMISS: &str = "Dismiss";
pub const NOTICES_MORE: &str = "more notices";
pub const NO_LIBRARY: &str = "No recordings folder is chosen. Choose the folder your recordings are saved in.";
pub const CHOOSE_LIBRARY: &str = "Choose recordings folder";
pub const PREPARING: &str = "Preparing this campaign’s data in the background";
pub const PREVIOUS_HOUR: &str = "Previous hour";
pub const NEXT_HOUR: &str = "Next hour";
pub const PLAY: &str = "Play";
pub const PAUSE: &str = "Pause";
pub const FAILURE_DETAILS: &str = "Failure details";
pub const COPY_DETAILS: &str = "Copy details";
pub const CLOSE_DETAILS: &str = "Close details";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FailureDetail {
    pub title: String,
    pub detail: String,
}

pub const SCANNING: &str = "Reading the recordings folder…";
pub const EMPTY_FOLDER: &str = "No recordings in this folder yet.";
pub const READ_AGAIN: &str = "Read the folder again";
pub const OPEN_ALREADY: &str = "open";
pub const HISTORY: &str = "Campaign history";
pub const GOES_ON_FROM: &str = "Goes on from";
pub const AS_RECORDED: &str = "As the recording decides";
pub const NOT_OPENED: &str = "This campaign couldn’t be opened";

pub fn no_match(query: &str) -> String {
    format!("No recordings match “{query}”.")
}

pub fn unreadable(name: &str, why: &str) -> String {
    format!("{name} couldn’t be read: {why}")
}

pub fn history_labels(branches: &[Branch]) -> BTreeMap<u64, String> {
    use widget_core::date::format_day;
    let names: Vec<String> = branches
        .iter()
        .map(|branch| match (branch.main, branch.fork) {
            (true, _) => "Main history".to_owned(),
            (false, Some(fork)) => format!("Left behind {}", format_day(fork)),
            (false, None) => format!("Separate, from {}", format_day(branch.extent.first)),
        })
        .collect();
    branches
        .iter()
        .enumerate()
        .map(|(at, branch)| {
            let same = names.iter().filter(|name| **name == names[at]).count();
            let number = names[..at].iter().filter(|name| **name == names[at]).count() + 1;
            (branch.id, if same > 1 { format!("{} ({number})", names[at]) } else { names[at].clone() })
        })
        .collect()
}

pub fn history_row(branch: &Branch, labels: &BTreeMap<u64, String>) -> String {
    use widget_core::date::format_date_time;
    let label = labels.get(&branch.id).cloned().unwrap_or_else(|| branch.id.to_string());
    format!("{label} · {} to {}", format_date_time(branch.extent.first), format_date_time(branch.extent.last))
}

pub fn choice_row(first: i32, last: i32) -> String {
    use widget_core::date::format_date_time;
    format!("Play of {} – {}", format_date_time(first), format_date_time(last))
}

fn join_note(join: &Join) -> String {
    let at = widget_core::date::format_date_time(join.at);
    match join.evidence {
        Evidence::Unconfirmed => format!("From {at}: the recording can’t tell which save this play was loaded from, so it goes on from the latest play."),
        Evidence::Unrecorded => format!("Before {at}: play the recorder didn’t see. This goes on from the latest recorded play."),
        Evidence::Chosen => format!("From {at}: goes on from the play you chose."),
        Evidence::Confirmed => format!("From {at}: goes on from the play the recording confirms."),
    }
}

pub fn marks(branch: &Branch) -> Vec<(i32, i32, String)> {
    use widget_core::date::format_date_time;
    let gaps = branch.gaps.iter().map(|gap| (gap.first, gap.last, format!("Not recorded · {} – {}", format_date_time(gap.first), format_date_time(gap.last))));
    let fork = branch.fork.map(|hour| (hour, hour, format!("Fork · {}: this history was left behind here when the game was loaded from an earlier save", format_date_time(hour))));
    let joins = branch.joins.iter().map(|join| (join.at, join.at, format!("Fork · {}: this history goes on from a load here", format_date_time(join.at))));
    gaps.chain(fork).chain(joins).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    App(Box<AppEvent>),
    RetryMap,
    RetryBake,
    PickFolder(crate::settings_page::Folder),
    PickTheme,
    PickImage,
    PickExport(app_state::settings::Theme),
    CopyDiagnostics,
    CopyText(String),
    CloseDetail,
    CloseIconMenu,
    ActivateWidget { placement: app_state::layout::PlacementId, key: scene_marks::Key, stamp: u64 },
    StaleActivation,
    FocusWidget { placement: app_state::layout::PlacementId },
    MapAccess(egui::accesskit::ActionRequest),
    ActivateDetail { id: app_state::details::DetailId, key: scene_marks::Key },
    FocusDetail { id: app_state::details::DetailId },
    Aircraft(crate::details::aircraft::Action),
}

impl Act {
    pub fn app(event: AppEvent) -> Act {
        Act::App(Box::new(event))
    }
}

pub struct Shown<'a> {
    pub app: &'a App,
    pub map: Option<&'a app_state::map::MapView>,
    pub map_refused: Option<&'a str>,
    pub grid_height: f32,
    pub semantics: &'a [crate::access::Frame],
    pub spots: &'a [Spot],
    pub tooltips: &'a [(widget_core::Tooltip, egui::Rect)],
    pub tooltip_art: &'a BTreeMap<Arc<str>, egui::TextureId>,
    pub country_flags: &'a BTreeMap<Arc<str>, egui::TextureId>,
    pub row_choices: Option<&'a crate::arrange::RowChoices>,
    pub columns: &'a [(f32, f32)],
    pub cells: Option<crate::arrange::Grid>,
    pub unavailable: &'a BTreeMap<ViewRef, String>,
    pub header: Option<&'a HeaderShown>,
    pub diagnostics: Option<&'a str>,
    pub draft_refused: &'a crate::settings_page::DraftRefused,
    pub detail: Option<&'a FailureDetail>,
    pub icon_menu: Option<&'a crate::popovers::IconMenu>,
    pub pointer: Option<egui::Pos2>,
    pub announcement: Option<&'a str>,
    pub map_access: Option<crate::access::MapTree<'a>>,
    pub details: &'a [crate::access::Window],
    pub aircraft: Option<crate::details::aircraft::View<'a>>,
}

#[derive(Clone, Debug)]
pub struct HeaderShown {
    pub role: Role,
    pub chosen: Option<crate::header::Country>,
    pub player: Option<crate::header::Country>,
    pub gone: bool,
    pub pending: bool,
    pub error: Option<String>,
    pub flag: Option<Result<egui::TextureId, String>>,
    pub flag_reasons: BTreeMap<Arc<str>, String>,
    pub list: Arc<[crate::header::Country]>,
}

pub fn header_country_popover_id(role: Role) -> egui::Id {
    egui::Id::new(("header country popover", role.0))
}

#[derive(Clone, Debug, PartialEq)]
pub struct A11y {
    pub id: egui::accesskit::NodeId,
    pub depth: usize,
    pub role: String,
    pub label: Option<String>,
    pub value: Option<String>,
    pub bounds: Option<egui::Rect>,
    pub focused: bool,
    pub actions: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChromeLayout {
    pub title_height: f32,
    pub sidebar_width: f32,
    pub transport_height: f32,
    pub content_width: f32,
    pub slider_min_width: f32,
}

pub fn chrome_layout(c: &scene_style::ChromeStyle, screen_width: f32, sidebar_shown: bool, preferred_sidebar: f32) -> ChromeLayout {
    let target = if screen_width < c.compact_below { preferred_sidebar.min(c.sidebar_compact_width) } else { preferred_sidebar };
    let sidebar_width = if sidebar_shown { target.min((screen_width - c.min_content_width).max(0.0)).max(0.0) } else { 0.0 };
    let content_width = (screen_width - sidebar_width).max(0.0);
    ChromeLayout {
        title_height: c.title_bar_height,
        sidebar_width,
        transport_height: c.transport_height,
        content_width,
        slider_min_width: c.transport_slider_min_width.min(content_width),
    }
}

pub struct Out {
    pub acts: Vec<Act>,
    pub scroll: f32,
    pub repaint: Option<f64>,
    pub central: egui::Rect,
    pub typing: Option<app_state::input::Field>,
    pub platform: egui::PlatformOutput,
}

pub struct Chrome {
    ctx: egui::Context,
    renderer: egui_wgpu::Renderer,
    time: f64,
    search: String,
    focus_search: bool,
    drafts: BTreeMap<crate::settings_page::Folder, String>,
    scroll_by: f32,
    kit: Kit,
    tree: BTreeMap<egui::accesskit::NodeId, (A11y, Vec<egui::accesskit::NodeId>)>,
    root: Option<egui::accesskit::NodeId>,
    focus: Option<egui::accesskit::NodeId>,
    painting: Option<(Vec<egui::ClippedPrimitive>, egui_wgpu::ScreenDescriptor)>,
    textures: egui::TexturesDelta,
    pub causes: Vec<String>,
}

impl Drop for Chrome {
    fn drop(&mut self) {
        self.textures.clear();
    }
}

fn search_id() -> egui::Id {
    egui::Id::new("battleplan search")
}

impl Chrome {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, tokens: &Tokens, styles: &FamilyStyles, reduced: bool) -> Self {
        let ctx = egui::Context::default();
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
        ctx.set_fonts(crate::style::fonts());
        ctx.enable_accesskit();
        let renderer = egui_wgpu::Renderer::new(device, format, egui_wgpu::RendererOptions::default());
        let mut chrome = Self {
            ctx,
            renderer,
            time: 0.0,
            search: String::new(),
            focus_search: false,
            drafts: Default::default(),
            scroll_by: 0.0,
            kit: Kit::new(tokens, styles, reduced),
            tree: Default::default(),
            root: None,
            focus: None,
            painting: None,
            textures: Default::default(),
            causes: Vec::new(),
        };
        chrome.restyle(tokens, styles, reduced);
        chrome
    }

    pub fn restyle(&mut self, tokens: &Tokens, styles: &FamilyStyles, reduced: bool) {
        let style = crate::style::egui_style(tokens, styles, reduced);
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            self.ctx.set_style_of(theme, style.clone());
        }
        self.ctx.set_theme(if tokens.mode == scene_style::Mode::Dark { egui::Theme::Dark } else { egui::Theme::Light });
        self.kit = Kit::new(tokens, styles, reduced);
    }

    pub fn kit(&self) -> &Kit {
        &self.kit
    }

    pub fn context(&self) -> &egui::Context {
        &self.ctx
    }

    pub fn scroll_by(&mut self, points: f32) {
        self.scroll_by += points;
    }

    pub fn focus_search(&mut self) {
        self.focus_search = true;
    }

    pub fn find(&self, label: &str) -> Option<egui::Pos2> {
        let tree = self.tree();
        let named = |node: &&A11y| (node.label.as_deref() == Some(label) || node.value.as_deref() == Some(label)) && node.bounds.is_some();
        tree.iter().filter(named).rfind(|node| !["Label", "Group", "TextRun"].contains(&node.role.as_str())).or_else(|| tree.iter().filter(named).next_back()).and_then(|node| node.bounds).map(|bounds| bounds.center())
    }

    pub fn find_id(&self, label: &str) -> Option<egui::accesskit::NodeId> {
        let tree = self.tree();
        let named = |node: &&A11y| node.label.as_deref() == Some(label) || node.value.as_deref() == Some(label);
        tree.iter().filter(named).rfind(|node| !["Label", "Group", "TextRun"].contains(&node.role.as_str())).or_else(|| tree.iter().filter(named).next_back()).map(|node| node.id)
    }

    pub fn tree(&self) -> Vec<A11y> {
        let mut out = Vec::new();
        let mut stack: Vec<(egui::accesskit::NodeId, usize)> = self.root.into_iter().map(|root| (root, 0)).collect();
        while let Some((id, depth)) = stack.pop() {
            let Some((node, children)) = self.tree.get(&id) else { continue };
            out.push(A11y { depth, focused: self.focus == Some(id), ..node.clone() });
            stack.extend(children.iter().rev().map(|child| (*child, depth + 1)));
        }
        out
    }

    #[expect(clippy::too_many_arguments, reason = "one frame's whole input to the chrome, each part from a different owner")]
    pub fn run(&mut self, shown: &Shown<'_>, events: Vec<egui::Event>, size: crate::shell::Pixels, pixels_per_point: f32, zoom: f32, dt: f64, focused: bool) -> Out {
        self.time += dt;
        if self.ctx.zoom_factor() != zoom {
            self.ctx.set_zoom_factor(zoom);
        }
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32) / (pixels_per_point * zoom));
        let mut raw = egui::RawInput {
            screen_rect: Some(screen),
            max_texture_side: None,
            time: Some(self.time),
            predicted_dt: dt as f32,
            focused,
            events,
            ..Default::default()
        };
        let viewport = raw.viewports.entry(egui::ViewportId::ROOT).or_default();
        viewport.native_pixels_per_point = Some(pixels_per_point);
        viewport.inner_rect = Some(screen);
        viewport.focused = Some(focused);
        let mut acts = Vec::new();
        let mut central = screen;
        if std::mem::take(&mut self.focus_search) {
            self.ctx.memory_mut(|memory| memory.request_focus(search_id()));
        }
        let kit = self.kit.clone();
        let search = &mut self.search;
        let drafts = &mut self.drafts;
        let scroll_by = std::mem::take(&mut self.scroll_by);
        let mut scroll = 0.0;
        let output = self.ctx.run_ui(raw, |ui| {
            let app = shown.app;
            let layout = chrome_layout(&kit.c, screen.width(), app.settings().value().sidebar.shown, f32::from(app.settings().value().sidebar.width));
            if let Some(header) = shown.header {
                crate::components::picker::store_flag_reasons(ui.ctx(), header.flag_reasons.clone());
                crate::components::picker::store_countries_status(ui.ctx(), header.pending, header.error.clone());
            }
            title(ui, shown, &kit, layout.title_height, layout.content_width, &mut acts);
            if layout.sidebar_width > 0.0 {
                egui::Panel::left("sidebar").exact_size(layout.sidebar_width).resizable(false).show(ui, |ui| match app.location() {
                    Location::Settings(_) => crate::settings_page::nav(ui, &kit, app, &mut acts),
                    Location::Map | Location::Analytics => sidebar(ui, &kit, shown, search, &mut acts),
                });
            }
            egui::Panel::top("transport").exact_size(layout.transport_height).show(ui, |ui| transport(ui, &kit, shown, layout.slider_min_width, &mut acts));
            notices(ui, shown, &kit, &mut acts);
            let analytics = app.location() == Location::Analytics && app.campaigns().shown().is_some();
            let response = egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| match app.location() {
                Location::Settings(section) => crate::settings_page::page(ui, &kit, app, section, (shown.diagnostics, shown.draft_refused), drafts, &mut acts),
                Location::Analytics if analytics => {
                    egui::Frame::new().inner_margin(kit.space(SpaceRole::Sm) as i8).show(ui, |ui| crate::arrange::toolbar(ui, &kit, app, &mut acts));
                    let (rect, offset) = grid(ui, shown.grid_height, scroll_by);
                    let editing = crate::arrange::editing(app).is_some();
                    if editing {
                        crate::arrange::guides(ui, &kit, rect, shown.columns);
                    }
                    central = rect;
                    scroll = offset;
                    crate::access::join(ui, shown.semantics, pixels_per_point * zoom, editing, &mut acts);
                    crate::access::windows(ui, shown.details, pixels_per_point * zoom, &mut acts);
                }
                Location::Map | Location::Analytics => {
                    page(ui, &kit, shown, &mut acts);
                    crate::access::windows(ui, shown.details, pixels_per_point * zoom, &mut acts);
                }
            });
            if !analytics {
                central = response.response.rect;
            }
            let ctx = ui.ctx().clone();
            if analytics {
                let chooser = crate::arrange::CountryChooser { list: shown.header.map_or(&[][..], |header| &header.list), flags: shown.country_flags, rows: shown.row_choices };
                crate::arrange::overlays(&ctx, &kit, app, shown.spots, central, shown.cells.as_ref(), shown.unavailable, &chooser, shown.icon_menu, shown.pointer, &mut acts);
                if crate::arrange::editing(app).is_none() {
                    for (at, (tip, anchor)) in shown.tooltips.iter().enumerate() {
                        kit_ui::tooltip(&ctx, &kit, egui::Id::new(("tooltip", at)), tip, *anchor, &|art| shown.tooltip_art.get(&art.handle).copied());
                    }
                }
            }
            if let Some(aircraft) = &shown.aircraft
                && aircraft.open
                && shown.app.location() == Location::Map
                && let Some(app_state::map::MapView::Ready { camera, .. }) = shown.map
                && camera.mode == app_state::map::CameraMode::Fly
            {
                crate::details::aircraft::popover(&ctx, &kit, camera, aircraft, &mut acts);
            }
            if let Some(detail) = shown.detail {
                detail_modal(&ctx, &kit, detail, &mut acts);
            }
            if let Some(text) = shown.announcement {
                let status = ui.new_child(egui::UiBuilder::new().id_salt("widget announcement").max_rect(egui::Rect::from_min_size(central.min, egui::Vec2::ZERO)));
                ctx.accesskit_node_builder(status.unique_id(), |node| {
                    node.set_role(egui::accesskit::Role::Status);
                    node.set_label(text);
                });
            }
            crate::settings_page::prompt(&ctx, &kit, app, &mut acts);
        });
        let typing = match self.ctx.memory(|memory| memory.focused()) {
            Some(id) if id == search_id() => Some(app_state::input::Field::Search),
            Some(id) if egui::text_edit::TextEditState::load(&self.ctx, id).is_some() => Some(app_state::input::Field::Other(u32::try_from(id.value() % u64::from(u32::MAX)).unwrap_or_default())),
            _ => None,
        };
        if let Some(update) = &output.platform_output.accesskit_update {
            if let Some(tree) = &update.tree {
                self.root = Some(tree.root);
                let live: std::collections::BTreeSet<_> = update.nodes.iter().map(|(id, _)| *id).collect();
                self.tree.retain(|id, _| live.contains(id));
            }
            self.focus = Some(update.focus);
            for (id, node) in &update.nodes {
                let bounds = node.bounds().map(|b| egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32)));
                let actions: Vec<String> = [
                    egui::accesskit::Action::Click,
                    egui::accesskit::Action::Focus,
                    egui::accesskit::Action::SetValue,
                    egui::accesskit::Action::Increment,
                    egui::accesskit::Action::Decrement,
                ]
                .into_iter()
                .filter(|action| node.supports_action(*action))
                .map(|action| format!("{action:?}"))
                .collect();
                let shown = A11y { id: *id, depth: 0, role: format!("{:?}", node.role()), label: node.label().map(str::to_owned), value: node.value().map(str::to_owned), bounds, focused: false, actions };
                self.tree.insert(*id, (shown, node.children().to_vec()));
            }
        }
        let primitives = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        self.textures.append(output.textures_delta);
        self.painting = Some((primitives, egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point: output.pixels_per_point }));
        let repaint = output.viewport_output.get(&egui::ViewportId::ROOT).map(|root| root.repaint_delay).filter(|delay| *delay < std::time::Duration::MAX).map(|delay| delay.as_secs_f64());
        self.causes = self.ctx.repaint_causes().iter().map(|cause| cause.to_string()).collect();
        Out { acts, scroll, central, typing, repaint, platform: output.platform_output }
    }

    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder) -> Vec<wgpu::CommandBuffer> {
        for (id, deltas) in self.textures.set.drain() {
            for delta in deltas {
                self.renderer.update_texture(device, queue, id, &delta);
            }
        }
        let Some((primitives, screen)) = &self.painting else { return Vec::new() };
        self.renderer.update_buffers(device, queue, encoder, primitives, screen)
    }

    pub fn render(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        if let Some((primitives, screen)) = self.painting.take() {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("chrome"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.renderer.render(&mut pass.forget_lifetime(), &primitives, &screen);
        }
        for id in self.textures.free.drain() {
            self.renderer.free_texture(&id);
        }
    }
}

fn recording_name(app: &App) -> Option<String> {
    app.campaigns().shown().map(|(recording, _)| app.notes().value().name(recording).to_owned())
}

pub fn header_country(ui: &mut egui::Ui, kit: &Kit, header: &HeaderShown, flags: &BTreeMap<Arc<str>, egui::TextureId>, container_width: f32, acts: &mut Vec<Act>) {
    use app_state::country::HeaderEvent;
    use crate::components::picker::{self, FlagLook, HEADER_PICKER_WIDTH, HeaderTrigger, LIST_MAX_HEIGHT, PICKER_PAD, PickerAction, PickerConfig};
    use crate::header::{FIND_COUNTRY, FOLLOW_PLAYER, HEADER, NAME_NOT_RECORDED, PLAYER, SEARCH_COUNTRIES};
    use crate::icons::Icon;

    let pop_id = header_country_popover_id(header.role);
    let trigger_id = egui::Id::new(("header country trigger", header.role.0));
    let open = kit_ui::popover_is_open(ui.ctx(), pop_id);
    let accessible_tail = header.chosen.as_ref().map_or_else(|| PLAYER.to_owned(), crate::header::Country::label);
    let accessible_label = format!("{HEADER}: {accessible_tail}");

    let shown_country = header.chosen.as_ref().or(header.player.as_ref());
    let (title, missing_note, tooltip) = match shown_country {
        Some(country) if header.gone && header.chosen.is_some() => (
            country.tag.as_str(),
            Some("Not at this date"),
            Some(app_state::country::gone(&country.tag)),
        ),
        Some(country) => match country.display_name() {
            Some(name) => (name, None, country.name_missing.clone()),
            None => (country.tag.as_str(), Some(NAME_NOT_RECORDED), country.name_missing.clone()),
        },
        None => (PLAYER, None, None),
    };
    let flag_look = match &header.flag {
        Some(Ok(texture)) => Some(FlagLook::Loaded(*texture)),
        Some(Err(why)) => Some(FlagLook::Missing {
            tag: shown_country.map_or("", |country| country.tag.as_str()),
            reason: Some(why.as_str()),
        }),
        None if shown_country.is_some() => Some(FlagLook::Pending),
        None => None,
    };
    let trigger = picker::header_trigger(
        ui,
        kit,
        HeaderTrigger {
            id: trigger_id,
            open,
            disabled: false,
            accessible_label: &accessible_label,
            title,
            missing_note,
            tooltip: tooltip.as_deref(),
            flag: flag_look,
            leading_icon: flag_look.is_none().then_some(Icon::Globe),
            container_width,
        },
    );
    if trigger.clicked() {
        kit_ui::popover_toggle(ui.ctx(), pop_id, Some(trigger.id));
    }
    if kit_ui::popover_is_open(ui.ctx(), pop_id) {
        let mut entries = Vec::with_capacity(header.list.len() + 1);
        entries.push(picker::unset_entry(FOLLOW_PLAYER, Icon::Globe, header.chosen.is_none()));
        for country in header.list.iter() {
            let selected = header.chosen.as_ref().is_some_and(|chosen| chosen.tag == country.tag);
            entries.push(picker::country_entry(country, selected));
        }
        let gone_notes: Vec<String> = if header.gone {
            header.chosen.as_ref().map(|chosen| app_state::country::gone(&chosen.tag)).into_iter().collect()
        } else {
            Vec::new()
        };
        let config = kit_ui::PopoverConfig::new(pop_id, kit_ui::AnchorRect::of(trigger.rect), "Choose country")
            .align(kit_ui::PopoverAlign::Start)
            .width(HEADER_PICKER_WIDTH)
            .padding(egui::Vec2::splat(PICKER_PAD))
            .opener(kit_ui::popover_opener(ui.ctx(), pop_id));
        let out = kit_ui::popover(ui.ctx(), kit, config, |ui, scope| {
            let picked = picker::picker(
                ui,
                kit,
                scope,
                PickerConfig {
                    id: pop_id.with("list"),
                    search_label: FIND_COUNTRY,
                    search_placeholder: SEARCH_COUNTRIES,
                    max_height: LIST_MAX_HEIGHT,
                    multi: false,
                    loading: header.pending && header.list.is_empty(),
                    error: header.error.as_deref(),
                    empty_message: "No countries at this date.",
                    no_match: &|query| format!("{query} isn’t in this recording at this date."),
                    gone: &gone_notes,
                    autofocus_search: true,
                },
                &entries,
                flags,
            );
            if let Some(action) = picked {
                match action {
                    PickerAction::Unset => acts.push(Act::app(AppEvent::Header(header.role, HeaderEvent::Follow))),
                    PickerAction::Choose(tag) => {
                        if let Some(country) = header.list.iter().find(|country| country.tag == tag) {
                            acts.push(Act::app(AppEvent::Header(header.role, HeaderEvent::Pick { tag: country.tag.clone(), slot: country.slot })));
                        }
                    }
                }
                scope.close();
            }
        });
        if out.closed {
            kit_ui::popover_close(ui.ctx(), pop_id, false);
        }
    }
}

fn title(ui: &mut egui::Ui, shown: &Shown<'_>, kit: &Kit, height: f32, content_width: f32, acts: &mut Vec<Act>) {
    egui::Panel::top("title").exact_size(height).show(ui, |ui| {
        ui.horizontal_centered(|ui| {
            kit_ui::heading(ui, kit, app_name());
            if let Some(name) = recording_name(shown.app) {
                ui.separator();
                ui.label(kit.text(name, TypeRole::Body, kit.c.quiet_ink));
            }
            if let Some(header) = shown.header {
                ui.separator();
                header_country(ui, kit, header, shown.country_flags, content_width, acts);
            }
            if shown.app.location() == Location::Map
                && let Some(app_state::map::MapView::Ready { camera, .. }) = shown.map
            {
                ui.separator();
                crate::map_controls::camera(ui, kit, camera, acts);
                if camera.mode == app_state::map::CameraMode::Fly
                    && let Some(aircraft) = &shown.aircraft
                {
                    crate::details::aircraft::trigger(ui, kit, camera, aircraft, acts);
                }
            }
        });
    });
}

pub fn app_name() -> &'static str {
    "BattlePlan"
}

fn sidebar(ui: &mut egui::Ui, kit: &Kit, shown: &Shown<'_>, search: &mut String, acts: &mut Vec<Act>) {
    let app = shown.app;
    ui.add_space(kit.space(SpaceRole::Sm));
    if kit_ui::row(ui, kit, app.location() == Location::Map, "Campaign map").clicked() {
        acts.push(Act::app(AppEvent::Go(Location::Map)));
    }
    if kit_ui::row(ui, kit, false, "Settings").clicked() {
        acts.push(Act::app(AppEvent::Go(Location::Settings(app_state::app::Section::Folders))));
    }
    ui.separator();
    kit_ui::group(ui, kit, "Analytics");
    let document = app.pages().document();
    for page in &document.pages {
        let on = app.location() == Location::Analytics && document.shown == page.id;
        if kit_ui::row(ui, kit, on, &page.label).clicked() {
            acts.push(Act::app(AppEvent::Go(Location::Analytics)));
            if document.shown != page.id {
                acts.push(Act::app(AppEvent::Pages(PagesEvent::Show(PageId(page.id.0.clone())))));
            }
        }
    }
    ui.separator();
    campaigns(ui, kit, app, acts);
    ui.separator();
    kit_ui::group(ui, kit, "Library");
    let field = kit_ui::field(ui, kit, search, SEARCH, search_id());
    let entered = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
    let query = search.trim().to_lowercase();
    let library = app.library();
    let (entries, problem, folder) = match library.state() {
        Listing::NoFolder => (&[][..], Some(NO_LIBRARY.to_owned()), None),
        Listing::Reading { entries, folder, .. } if entries.is_empty() => (&[][..], Some(SCANNING.to_owned()), Some(folder)),
        Listing::Reading { entries, folder, .. } | Listing::Listed { entries, folder } => (entries.as_slice(), None, Some(folder)),
        Listing::Failed { entries, why, folder } => (entries.as_slice(), Some(why.clone()), Some(folder)),
    };
    let troubled = problem.is_some();
    if let Some(problem) = problem {
        ui.label(kit.text(problem, TypeRole::Body, kit.c.quiet_ink));
        match app.library().state() {
            Listing::Failed { .. } if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, TRY_AGAIN).clicked() => acts.push(Act::app(AppEvent::Library(LibraryEvent::Retry))),
            Listing::NoFolder if kit_ui::button(ui, kit, Kind::Primary, Size::Small, CHOOSE_LIBRARY).clicked() => acts.push(Act::PickFolder(crate::settings_page::Folder::Recordings)),
            _ => {}
        }
    }
    let labels = entry_labels(entries, folder.map(std::path::PathBuf::as_path));
    let matching: Vec<_> = entries.iter().zip(&labels).filter(|(_, label)| query.is_empty() || label.to_lowercase().contains(&query)).collect();
    if !troubled {
        let quiet = |ui: &mut egui::Ui, text: String| ui.label(kit.text(text, TypeRole::Body, kit.c.quiet_ink));
        if entries.is_empty() && library.unread().is_empty() {
            quiet(ui, EMPTY_FOLDER.to_owned());
        } else if matching.is_empty() && !query.is_empty() {
            quiet(ui, no_match(search.trim()));
        }
    }
    if entered && let [(only, _)] = matching.as_slice() {
        acts.push(Act::app(AppEvent::Open(only.path.clone())));
    }
    egui::ScrollArea::vertical().id_salt("library").show(ui, |ui| {
        for (entry, label) in matching {
            let holder = app.campaigns().holding(&entry.path);
            let shown = holder.is_some() && holder == app.campaigns().shown_role();
            let text = if holder.is_some() && !shown { format!("{label} · {OPEN_ALREADY}") } else { label.clone() };
            if kit_ui::row(ui, kit, shown, &text).on_hover_text(entry.path.display().to_string()).clicked() {
                acts.push(Act::app(AppEvent::Open(entry.path.clone())));
            }
        }
        for entry in library.unread() {
            let name = entry.path.file_name().map_or_else(|| entry.name.clone(), |name| name.to_string_lossy().into_owned());
            ui.label(kit.text(unreadable(&name, entry.unread.as_deref().unwrap_or_default()), TypeRole::Body, kit.c.quiet_ink)).on_hover_text(entry.path.display().to_string());
        }
        if !library.unread().is_empty() && kit_ui::button(ui, kit, Kind::Secondary, Size::Small, READ_AGAIN).clicked() {
            acts.push(Act::app(AppEvent::Library(LibraryEvent::Refresh)));
        }
    });
}

pub fn entry_labels(entries: &[app_state::library::Entry], root: Option<&std::path::Path>) -> Vec<String> {
    entries
        .iter()
        .map(|entry| {
            let twins = entries.iter().filter(|other| other.name.to_lowercase() == entry.name.to_lowercase()).count();
            if twins <= 1 {
                return entry.name.clone();
            }
            let parent = entry.path.parent();
            let within = parent.zip(root).and_then(|(parent, root)| parent.strip_prefix(root).ok()).filter(|within| !within.as_os_str().is_empty());
            match within.or_else(|| parent.and_then(std::path::Path::file_name).map(std::path::Path::new)) {
                Some(place) => format!("{} · {}", entry.name, place.display()),
                None => entry.path.display().to_string(),
            }
        })
        .collect()
}

fn campaigns(ui: &mut egui::Ui, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    let shown = app.campaigns().shown_role();
    for (role, slot) in app.campaigns().roles() {
        let name = slot.path().and_then(|path| path.file_stem()).map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let row_height = kit.c.tab_height.max(kit.c.button_small_height);
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), row_height), Layout::right_to_left(Align::Center), |ui| {
            if kit_ui::button(ui, kit, Kind::Quiet, Size::Small, "Close").on_hover_text(format!("Close {name}")).clicked() {
                acts.push(Act::app(AppEvent::Campaign(role, CampaignEvent::Close)));
            }
            if matches!(slot.state(), Campaign::Failed { .. }) && kit_ui::button(ui, kit, Kind::Secondary, Size::Small, TRY_AGAIN).clicked() {
                acts.push(Act::app(AppEvent::Campaign(role, CampaignEvent::Retry)));
            }
            let label = match slot.state() {
                Campaign::Opening { .. } => format!("{name} · opening…"),
                Campaign::Failed { .. } => format!("{name} · couldn’t open"),
                Campaign::Open { recording, .. } => app.notes().value().name(recording).to_owned(),
                Campaign::Empty => name.clone(),
            };
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                if kit_ui::tab(ui, kit, shown == Some(role), &label).clicked() {
                    acts.push(Act::app(AppEvent::Show(role)));
                }
            });
        });
        if let Campaign::Failed { why, .. } = slot.state() {
            ui.label(kit.text(why, TypeRole::Body, kit.c.quiet_ink));
        }
    }
}

fn transport(ui: &mut egui::Ui, kit: &Kit, shown: &Shown<'_>, slider_min_width: f32, acts: &mut Vec<Act>) {
    let app = shown.app;
    let marks = app.campaigns().shown().map(|(_, branch)| marks(branch)).unwrap_or_default();
    let mut chosen = Vec::new();
    playback(ui, kit, app.sample(), app.playback().extent(), app.playback().speed(), &marks, slider_min_width, &mut |ui| history(ui, kit, app, &mut chosen), acts);
    acts.extend(chosen);
}

fn history(ui: &mut egui::Ui, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    let (Some(role), Some((recording, branch))) = (app.campaigns().shown_role(), app.campaigns().shown()) else { return };
    let notes: Vec<&Join> = branch.joins.iter().filter(|join| matches!(join.evidence, Evidence::Unconfirmed | Evidence::Unrecorded | Evidence::Chosen)).collect();
    if recording.branches.len() <= 1 && notes.is_empty() {
        return;
    }
    let labels = history_labels(&recording.branches);
    let title = format!("{HISTORY}: {}", labels.get(&branch.id).cloned().unwrap_or_default());
    let response = ui.menu_button(kit.text(title.as_str(), kit.c.button_font, kit.c.button_ink), |ui| {
        ui.set_max_width(kit.c.notice_max_width);
        for other in &recording.branches {
            if kit_ui::row(ui, kit, other.id == branch.id, &history_row(other, &labels)).clicked() {
                if other.id != branch.id {
                    acts.push(Act::app(AppEvent::Campaign(role, CampaignEvent::ChooseBranch(other.id))));
                }
                ui.close();
            }
        }
        if let Some(fork) = branch.fork {
            ui.label(kit.text(format!("Play from {} on was left behind when the game was loaded from an earlier save.", widget_core::date::format_date_time(fork)), TypeRole::Body, kit.c.quiet_ink));
        }
        for join in notes {
            ui.label(kit.text(join_note(join), TypeRole::Body, kit.c.quiet_ink));
            if join.choices.len() <= 1 && join.evidence != Evidence::Chosen {
                continue;
            }
            ui.label(kit.text(GOES_ON_FROM, TypeRole::Body, kit.c.quiet_ink));
            for choice in &join.choices {
                if kit_ui::row(ui, kit, join.parent == choice.segment, &choice_row(choice.extent.first, choice.extent.last)).clicked() {
                    acts.push(Act::app(AppEvent::ChooseJoin { role, segment: join.segment.clone(), parent: Some(choice.segment.clone()) }));
                    ui.close();
                }
            }
            if join.evidence == Evidence::Chosen && kit_ui::row(ui, kit, false, AS_RECORDED).clicked() {
                acts.push(Act::app(AppEvent::ChooseJoin { role, segment: join.segment.clone(), parent: None }));
                ui.close();
            }
        }
    });
    response.response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title.as_str()));
}

#[expect(clippy::too_many_arguments, reason = "the transport's whole input, each part from a different owner")]
fn playback(ui: &mut egui::Ui, kit: &Kit, sample: Option<playback_clock::Sample>, extent: Option<playback_clock::Extent>, current: Speed, marks: &[(i32, i32, String)], slider_min_width: f32, history: &mut dyn FnMut(&mut egui::Ui), acts: &mut Vec<Act>) {
    ui.horizontal_centered(|ui| {
        let (first, last) = extent.map_or((0, 0), |extent| (extent.first, extent.last));
        let hour = sample.map_or(first, |sample| sample.hour());
        let playing = sample.is_some_and(|sample| sample.playing);
        ui.add_enabled_ui(sample.is_some(), |ui| {
            if kit_ui::mark(ui, kit, Mark::Back, PREVIOUS_HOUR, sample.is_some() && hour > first).clicked() {
                acts.push(Act::app(AppEvent::Playback(PlaybackEvent::Step(Step::HourBack))));
            }
            let (mark, name) = if playing { (Mark::Pause, PAUSE) } else { (Mark::Play, PLAY) };
            if kit_ui::mark(ui, kit, mark, name, sample.is_some() && (playing || hour < last)).clicked() {
                acts.push(Act::app(AppEvent::Playback(PlaybackEvent::Toggle)));
            }
            if kit_ui::mark(ui, kit, Mark::On, NEXT_HOUR, sample.is_some() && hour < last).clicked() {
                acts.push(Act::app(AppEvent::Playback(PlaybackEvent::Step(Step::HourOn))));
            }
            crate::popovers::speed_menu(ui, kit, current, acts);
        });
        history(ui);
        let date = sample.map_or_else(|| "No campaign".to_owned(), |sample| widget_core::date::format_date_time(sample.hour()));
        ui.label(kit.text(date, kit.c.date_font, kit.c.button_ink));
        ui.add_enabled_ui(sample.is_some(), |ui| {
            let mut position = sample.map_or(f64::from(first), |sample| sample.position);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let label = ui.label(kit.text(TIMELINE, kit.c.group_font, kit.c.group_ink));
                ui.spacing_mut().slider_width = (ui.available_width() - ui.spacing().item_spacing.x).max(slider_min_width);
                let response = ui.add(egui::Slider::new(&mut position, f64::from(first)..=f64::from(last)).show_value(false)).labelled_by(label.id);
                let enabled = sample.is_some();
                response.widget_info(|| egui::WidgetInfo::slider(enabled, position, TIMELINE));
                if response.drag_started() {
                    acts.push(Act::app(AppEvent::Playback(PlaybackEvent::ScrubBegin(position))));
                } else if response.drag_stopped() {
                    acts.push(Act::app(AppEvent::Playback(PlaybackEvent::ScrubMove(position))));
                    acts.push(Act::app(AppEvent::Playback(PlaybackEvent::ScrubEnd)));
                } else if response.dragged() && response.changed() {
                    acts.push(Act::app(AppEvent::Playback(PlaybackEvent::ScrubMove(position))));
                } else if response.changed() {
                    acts.push(Act::app(AppEvent::Playback(PlaybackEvent::Seek(position.floor() as i32))));
                }
                let rect = response.rect;
                let span = f64::from(last - first).max(1.0);
                let at = |hour: i32| rect.left() + (f64::from(hour - first) / span) as f32 * rect.width();
                for (from, to, text) in marks {
                    let (left, right) = (at(*from), at(*to).max(at(*from) + kit.c.timeline_mark_min_width));
                    let area = egui::Rect::from_x_y_ranges(left..=right, rect.y_range());
                    ui.painter().rect_filled(area, 0.0, kit.ink(kit.c.quiet_ink));
                    let mark = ui.interact(area, ui.id().with(("timeline mark", from, to)), egui::Sense::hover()).on_hover_text(text.as_str());
                    mark.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, text.as_str()));
                }
            });
        });
    });
}

fn notice_text(notice: &Notice) -> String {
    match notice {
        Notice::Partial { detail } => format!("This recording is partial: {detail}"),
        Notice::Damaged { parts, detail } => format!("{parts} parts of this recording are damaged: {detail}"),
        Notice::UnrecognisedBuild { version } => version.clone(),
        Notice::Mods { detail } | Notice::ArtMissing { detail } => detail.clone(),
    }
}

fn notices(ui: &mut egui::Ui, shown: &Shown<'_>, kit: &Kit, acts: &mut Vec<Act>) {
    let app = shown.app;
    let mut lines: Vec<(String, Severity, Option<(&'static str, Act)>)> = Vec::new();
    if let Some((recording, _)) = app.campaigns().shown() {
        lines.extend(recording.notices.iter().map(|notice| (notice_text(notice), Severity::Warning, None)));
    }
    let bake_refused = app
        .campaigns()
        .shown_role()
        .and_then(|role| match app.campaigns().slot(role).map(app_state::session::Slot::state) {
            Some(Campaign::Open { recording, branch, joins, .. }) => app.bakes().of(&app_state::bake::Chain { revision: recording.revision.clone(), branch: *branch, joins: joins.clone() }),
            _ => None,
        })
        .is_some_and(|launch| matches!(launch.child, app_state::bake::Child::Refused { .. }));
    for notice in app.notices().shown() {
        if bake_refused && matches!(&notice.about, app_state::notice::About::Fact(about) if about == crate::shell::BAKE) {
            lines.push((notice.text.clone(), Severity::Error, Some((TRY_AGAIN, Act::RetryBake))));
            continue;
        }
        let dismiss = (notice.dismissal != app_state::notice::Dismissal::BySender).then(|| (DISMISS, Act::app(AppEvent::Notice(app_state::notice::NoticeEvent::Dismiss(notice.about.clone())))));
        lines.push((notice.text.clone(), Severity::Warning, dismiss));
    }
    if let Some(why) = failed_write(app.settings().state()) {
        lines.push((format!("Couldn’t save your settings: {why}"), Severity::Error, Some((TRY_AGAIN, Act::app(AppEvent::SettingsWrite(app_state::document::SaveEvent::Retry))))));
    }
    if let Some(why) = failed_write(app.layouts().state()) {
        lines.push((format!("Couldn’t save your pages and layouts: {why}"), Severity::Error, Some((TRY_AGAIN, Act::app(AppEvent::LayoutsWrite(app_state::document::SaveEvent::Retry))))));
    }
    if let app_state::document::Save::Failed { why, .. } = app.notes().state() {
        lines.push((format!("Couldn’t save campaign notes: {why}"), Severity::Error, Some((TRY_AGAIN, Act::app(AppEvent::NotesWrite(app_state::document::SaveEvent::Retry))))));
    }
    lines.sort_by_key(|(_, tone, _)| *tone != Severity::Error);
    if lines.is_empty() {
        return;
    }
    let mut lines = lines.into_iter();
    let first = lines.next();
    let rest: Vec<_> = lines.collect();
    egui::Panel::top("notices").show(ui, |ui| {
        ui.horizontal(|ui| {
            if let Some((text, tone, act)) = first {
                ui.set_max_width((ui.available_width() - kit.c.menu_width).max(kit.c.menu_width).min(kit.c.notice_max_width));
                let label = act.as_ref().map(|(label, _)| *label);
                if kit_ui::notice(ui, kit, tone, &text, label)
                    && let Some((_, act)) = act
                {
                    acts.push(act);
                }
            }
        });
        if !rest.is_empty() {
            ui.menu_button(kit.text(format!("{} {NOTICES_MORE}", rest.len()), kit.c.button_font, kit.c.button_ink), |ui| {
                ui.set_max_width(kit.c.notice_max_width);
                for (text, tone, act) in rest {
                    let label = act.as_ref().map(|(label, _)| *label);
                    if kit_ui::notice(ui, kit, tone, &text, label)
                        && let Some((_, act)) = act
                    {
                        acts.push(act);
                    }
                }
            });
        }
    });
}

fn failed_write<T>(state: &app_state::document::Save<T>) -> Option<&str> {
    match state {
        app_state::document::Save::Failed { why, .. } => Some(why),
        _ => None,
    }
}

fn grid(ui: &mut egui::Ui, height: f32, scroll_by: f32) -> (egui::Rect, f32) {
    let output = egui::ScrollArea::vertical().id_salt("grid").auto_shrink([false, false]).show(ui, |ui| {
        if scroll_by != 0.0 {
            ui.scroll_with_delta(egui::vec2(0.0, -scroll_by));
        }
        ui.set_min_height(height);
        ui.allocate_space(egui::vec2(ui.available_width(), height));
    });
    (output.inner_rect, output.state.offset.y)
}

fn page(ui: &mut egui::Ui, kit: &Kit, shown: &Shown<'_>, acts: &mut Vec<Act>) {
    let app = shown.app;
    let open = app.campaigns().shown().is_some();
    let message = |ui: &mut egui::Ui, title: &str, detail: &str| {
        ui.vertical_centered(|ui| {
            ui.add_space(kit.c.empty_page_pad_y);
            kit_ui::heading(ui, kit, title);
            ui.label(kit.text(detail, TypeRole::Body, kit.c.quiet_ink));
        });
    };
    let opening = app.campaigns().shown_role().and_then(|role| app.campaigns().slot(role)).is_some_and(|slot| matches!(slot.state(), Campaign::Opening { .. }));
    let failed = app.campaigns().shown_role().and_then(|role| app.campaigns().slot(role)).and_then(|slot| match slot.state() {
        Campaign::Failed { why, .. } => Some(why.as_str()),
        _ => None,
    });
    if let (Some(why), Location::Map | Location::Analytics) = (failed, app.location()) {
        message(ui, NOT_OPENED, why);
        return;
    }
    match app.location() {
        Location::Map => match shown.map {
            Some(app_state::map::MapView::Failed { why, .. }) => {
                message(ui, crate::map::COULD_NOT_OPEN, why);
                ui.vertical_centered(|ui| {
                    if kit_ui::button(ui, kit, Kind::Primary, Size::Regular, TRY_AGAIN).clicked() {
                        acts.push(Act::RetryMap);
                    }
                });
            }
            _ if opening => message(ui, OPENING, OPENING_DETAIL),
            Some(app_state::map::MapView::Creating { .. }) => message(ui, OPENING, OPENING_DETAIL),
            _ if !open => message(ui, NO_CAMPAIGN, NO_CAMPAIGN_DETAIL),
            _ => {
                crate::access::graft(ui, shown.map_access.as_ref(), acts);
                if let Some(refused) = shown.map_refused {
                    ui.label(kit.text(refused, TypeRole::Body, kit.c.quiet_ink));
                }
            }
        },
        Location::Analytics if opening => message(ui, OPENING, ""),
        Location::Analytics if !open => message(ui, NO_CAMPAIGN, NO_CAMPAIGN_DETAIL),
        Location::Analytics => {}
        Location::Settings(_) => {}
    }
}

fn detail_modal(ctx: &egui::Context, kit: &Kit, detail: &FailureDetail, acts: &mut Vec<Act>) {
    kit_ui::modal(ctx, kit, "failure details", |ui| {
        kit_ui::heading(ui, kit, &format!("{} · {FAILURE_DETAILS}", detail.title));
        let mut text = detail.detail.as_str();
        egui::ScrollArea::vertical().id_salt("failure details text").max_height(kit.c.picker_height).show(ui, |ui| {
            ui.add(egui::TextEdit::multiline(&mut text).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY));
        });
        ui.horizontal(|ui| {
            if kit_ui::button(ui, kit, Kind::Primary, Size::Regular, COPY_DETAILS).clicked() {
                acts.push(Act::CopyText(detail.detail.clone()));
            }
            if kit_ui::button(ui, kit, Kind::Secondary, Size::Regular, CLOSE_DETAILS).clicked() {
                acts.push(Act::CloseDetail);
            }
        });
    });
    if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
        acts.push(Act::CloseDetail);
    }
}

pub fn role_name(role: Role) -> String {
    format!("campaign {}", role.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_transport_status_is_gated_at_its_drawn_opacity() {
        let settings = app_state::settings::Settings::default();
        let styled = crate::style::styled(&crate::style::theme(&settings, scene_style::Mode::Dark).unwrap(), 1.0).unwrap();
        let kit = Kit::new(&styled.tokens, &styled.styles, false);
        let ctx = egui::Context::default();
        ctx.set_global_style(crate::style::egui_style(&styled.tokens, &styled.styles, false));
        let mut acts = Vec::new();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| playback(ui, &kit, None, None, Speed::DEFAULT, &[], kit.c.transport_slider_min_width, &mut |_| {}, &mut acts));
        for _ in 0..2 {
            out.textures_delta.clear();
            out = ctx.run_ui(egui::RawInput::default(), |ui| playback(ui, &kit, None, None, Speed::DEFAULT, &[], kit.c.transport_slider_min_width, &mut |_| {}, &mut acts));
        }
        out.textures_delta.clear();
        let status: Vec<egui::Color32> = out
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.text().starts_with("No campaign") => Some(text.galley.rows.iter().flat_map(|row| row.visuals.mesh.vertices.iter().map(|v| v.color)).collect::<Vec<_>>()),
                _ => None,
            })
            .flatten()
            .collect();
        assert!(!status.is_empty(), "the status text is drawn");
        let ink = kit.ink(kit.c.button_ink);
        assert!(status.iter().all(|&colour| colour == ink), "the status text is drawn at full opacity in its declared ink {ink:?}: {:?}", status.first());
    }

    #[test]
    fn style_owners_header_flag_is_decoupled_from_tooltip_and_tab_track() {
        let settings = app_state::settings::Settings::default();
        let styled = crate::style::styled(&crate::style::theme(&settings, scene_style::Mode::Dark).unwrap(), 1.0).unwrap();
        let mut kit = Kit::new(&styled.tokens, &styled.styles, false);
        kit.c.tooltip_swatch_size *= 3.0;
        kit.c.tab_track_pad *= 4.0;

        let ctx = egui::Context::default();
        ctx.set_fonts(crate::style::fonts());
        ctx.set_global_style(crate::style::egui_style(&styled.tokens, &styled.styles, false));
        let flag_id = egui::TextureId::Managed(1);
        let header = HeaderShown {
            role: Role(0),
            chosen: None,
            player: None,
            gone: false,
            pending: false,
            error: None,
            flag: Some(Ok(flag_id)),
            flag_reasons: BTreeMap::new(),
            list: Arc::from([]),
        };
        let empty_flags = BTreeMap::new();
        let mut acts = Vec::new();
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 120.0))),
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| {
            header_country(ui, &kit, &header, &empty_flags, 1000.0, &mut acts);
        });
        output.textures_delta.clear();

        let mut flag_rect = None;
        for clipped in &output.shapes {
            if let egui::Shape::Rect(rect) = &clipped.shape
                && rect.fill_texture_id() == flag_id
            {
                flag_rect = Some(rect.rect);
            }
        }
        let flag_rect = flag_rect.expect("header flag rect drawn");
        assert!(
            (flag_rect.width() - kit.c.header_flag_width).abs() < 0.05
                && (flag_rect.height() - kit.c.header_flag_height).abs() < 0.05,
            "header flag {:?} must use header_flag_width ({}) x header_flag_height ({}), independent of tooltip_swatch_size ({}) and tab_track_pad ({})",
            flag_rect.size(),
            kit.c.header_flag_width,
            kit.c.header_flag_height,
            kit.c.tooltip_swatch_size,
            kit.c.tab_track_pad
        );

        let sample = playback_clock::Sample {
            branch: 0,
            position: 10.0,
            playing: false,
            hours_per_second: 1.0,
            generation: 0,
        };
        let extent = playback_clock::Extent { first: 0, last: 100 };
        let marks = vec![(10, 10, "Fork".to_owned())];
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 60.0))),
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| {
            playback(ui, &kit, Some(sample), Some(extent), Speed::DEFAULT, &marks, kit.c.transport_slider_min_width, &mut |_| {}, &mut acts);
        });
        output.textures_delta.clear();
        let quiet = kit.ink(kit.c.quiet_ink);
        let mark_rect = output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Rect(rect) if rect.fill == quiet && rect.rect.width() > 0.0 && rect.rect.height() > 0.0 => Some(rect.rect),
                _ => None,
            })
            .expect("timeline mark rect drawn");
        assert!(
            (mark_rect.width() - kit.c.timeline_mark_min_width).abs() < 0.05,
            "timeline mark width {} must use timeline_mark_min_width ({}), independent of tab_track_pad ({})",
            mark_rect.width(),
            kit.c.timeline_mark_min_width,
            kit.c.tab_track_pad
        );

        let wide = chrome_layout(&kit.c, 1280.0, true, 232.0);
        assert_eq!(wide.sidebar_width, 232.0);
        assert_eq!(wide.content_width, 1048.0);
        assert_eq!(wide.title_height, kit.c.title_bar_height);
        assert_eq!(wide.slider_min_width, kit.c.transport_slider_min_width);

        let narrow = chrome_layout(&kit.c, 800.0, true, 232.0);
        assert_eq!(narrow.sidebar_width, kit.c.sidebar_compact_width);
        assert_eq!(narrow.sidebar_width + narrow.content_width, 800.0);

        let cramped = chrome_layout(&kit.c, 320.0, true, 232.0);
        assert_eq!(cramped.content_width, kit.c.min_content_width);
        assert_eq!(cramped.sidebar_width + cramped.content_width, 320.0);

        let hidden = chrome_layout(&kit.c, 800.0, false, 232.0);
        assert_eq!(hidden.sidebar_width, 0.0);
        assert_eq!(hidden.content_width, 800.0);
    }
}

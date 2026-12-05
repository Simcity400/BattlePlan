use std::collections::{BTreeMap, HashMap};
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
use crate::components::{self as kit_ui, Kind, Kit, Severity, Size};
use crate::missing::RECORDING_GAP;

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

pub const SCANNING: &str = crate::missing::BUSY;
pub const EMPTY_FOLDER: &str = "No recordings in this folder yet.";
pub const READ_AGAIN: &str = "Read the folder again";
pub const HISTORY: &str = "Campaign history";
pub const GOES_ON_FROM: &str = "Goes on from";
pub const AS_RECORDED: &str = "As the recording decides";
pub const NOT_OPENED: &str = "This campaign couldn’t be opened";
pub const EMPTY_PAGE: &str = "This page has no widgets yet";
pub const EMPTY_PAGE_DETAIL: &str = "Add widgets, or reset the page to its default arrangement from Edit.";
pub const ADD_WIDGETS: &str = "Add widgets";
pub const GAME_FOLDER_NOTICE: &str = "No game folder is set. Choose your game folder to draw country flags and map art.";
pub const USER_FOLDER_NOTICE: &str = "No Paradox user folder is set. Choose your Paradox user folder to draw mod flags and art.";
pub const RECORDING_DETAILS: &str = "Recording details";
pub const GAME_VERSION_UNVERIFIED: &str = "Game version unverified";
pub const RECORDING_DAMAGE: &str = "Recording damage";
pub const PARTIAL_RECORDING: &str = "Partial recording";
pub const MAP_AND_BATTLES_ONLY: &str = "Map and battles only";
pub const MODS: &str = "Mods";
pub const ART: &str = "Art";
pub const RECORDED_WITH: &str = "Recorded with";
pub const OLDER_RECORDING: &str = "Older recording";
pub const OPEN_FOLDER_SETTINGS: &str = "Open folder settings";
pub const SETUP_NOTE: &str = "Choose your game folders to see flags and art";
pub const CLEAR_SEARCH: &str = "Clear search";
pub const SHOW_MORE: &str = "Show more";
pub const OPEN_RECORDING: &str = "Open a recording…";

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
        Evidence::Unrecorded => format!("{at} · {RECORDING_GAP}"),
        Evidence::Unconfirmed | Evidence::Chosen | Evidence::Confirmed => at,
    }
}

pub fn marks(branch: &Branch) -> Vec<(i32, i32, String, bool)> {
    use widget_core::date::format_date_time;
    let gaps = branch.gaps.iter().map(|gap| (gap.first, gap.last, format!("{RECORDING_GAP} · {}–{}", format_date_time(gap.first), format_date_time(gap.last)), true));
    let fork = branch.fork.map(|hour| (hour, hour, format!("Fork · {}", format_date_time(hour)), false));
    let joins = branch.joins.iter().map(|join| (join.at, join.at, format!("Fork · {}", format_date_time(join.at)), false));
    gaps.chain(fork).chain(joins).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    App(Box<AppEvent>),
    RetryMap,
    RetryBake,
    RetryCountries,
    PickFolder(crate::settings_page::Folder),
    PickRecording,
    DetectFolders,
    PickTheme,
    PickImage,
    PickExport(app_state::settings::Theme),
    ListFonts,
    PickEncoder,
    CopyDiagnostics,
    CopyText(String),
    RefreshVisualMods,
    CloseDetail,
    CloseIconMenu,
    ActivateWidget { placement: app_state::layout::PlacementId, key: scene_marks::Key, stamp: u64 },
    StaleActivation,
    FocusWidget { placement: app_state::layout::PlacementId },
    MapAccess(egui::accesskit::ActionRequest),
    ActivateDetail { id: app_state::details::DetailId, key: scene_marks::Key },
    FocusDetail { id: app_state::details::DetailId },
    Aircraft(crate::details::aircraft::Action),
    Lifted(crate::arrange::Lift),
    Announce(String),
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
    pub map_loading: bool,
    pub map_tile: Option<egui::Rect>,
    pub grid_height: f32,
    pub semantics: &'a [crate::access::Frame],
    pub spots: &'a [Spot],
    pub tooltips: &'a [(widget_core::Tooltip, egui::Rect)],
    pub tooltip_art: &'a BTreeMap<Arc<str>, egui::TextureId>,
    pub country_flags: &'a BTreeMap<Arc<str>, egui::TextureId>,
    pub row_choices: Option<&'a crate::arrange::RowChoices>,
    pub cells: Option<crate::arrange::Grid>,
    pub unavailable: &'a BTreeMap<ViewRef, String>,
    pub header: Option<&'a HeaderShown>,
    pub diagnostics: Option<&'a str>,
    pub draft_refused: &'a crate::settings_page::DraftRefused,
    pub detail: Option<&'a FailureDetail>,
    pub icon_menu: Option<&'a crate::popovers::IconMenu>,
    pub fonts: Option<&'a [scene_text::InstalledFamily]>,
    pub pointer: Option<egui::Pos2>,
    pub announcement: Option<&'a str>,
    pub map_access: Option<crate::access::MapTree<'a>>,
    pub details: &'a [crate::access::Window],
    pub aircraft: Option<crate::details::aircraft::View<'a>>,
    pub prepared: Option<f32>,
    pub recording: Option<&'a crate::io::Reader>,
    pub export: crate::export::dialog::Shown<'a>,
    pub map_inputs: crate::map_gear::Inputs<'a>,
    pub encoders: Option<&'a str>,
}

pub struct PopOutShown<'a> {
    pub map: Option<&'a app_state::map::MapView>,
    pub loading: bool,
    pub access: Option<crate::access::MapTree<'a>>,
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
    pub campaign_flag: Option<egui::TextureId>,
    pub shield: Option<crate::shield_flag::Shield>,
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
    pub header_height: f32,
    pub sidebar_width: f32,
    pub content_width: f32,
    pub slider_min_width: f32,
}

pub fn sidebar_widths() -> (f32, f32) {
    let widths = app_state::settings::SIDEBAR_WIDTHS;
    (f32::from(*widths.start()), f32::from(*widths.end()))
}

pub fn chrome_layout(c: &scene_style::ChromeStyle, screen_width: f32, sidebar_shown: bool, preferred_sidebar: f32) -> ChromeLayout {
    let (least, most) = sidebar_widths();
    let target = preferred_sidebar.clamp(least, most);
    let sidebar_width = if sidebar_shown { target.min((screen_width - c.min_content_width).max(0.0)).max(0.0) } else { 0.0 };
    let content_width = (screen_width - sidebar_width).max(0.0);
    ChromeLayout { header_height: c.header_height, sidebar_width, content_width, slider_min_width: c.transport_slider_min_width.min(content_width) }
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
    mirror: crate::kept::Mirror,
    published: crate::access::Published,
    area: Option<egui::Rect>,
    kept: Option<crate::kept::Kept>,
    seen: crate::kept::Seen,
    work: crate::kept::Work,
    primitives: Vec<egui::ClippedPrimitive>,
    screen: Option<egui_wgpu::ScreenDescriptor>,
    fresh: bool,
    textures: egui::TexturesDelta,
    brand: Option<egui::TextureHandle>,
    pub causes: Vec<String>,
}

impl Drop for Chrome {
    fn drop(&mut self) {
        self.textures.clear();
    }
}

pub(crate) fn search_id() -> egui::Id {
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
            mirror: Default::default(),
            published: Default::default(),
            area: None,
            kept: None,
            seen: Default::default(),
            work: Default::default(),
            primitives: Vec::new(),
            screen: None,
            fresh: false,
            textures: Default::default(),
            brand: None,
            causes: Vec::new(),
        };
        chrome.restyle(tokens, styles, reduced);
        chrome
    }

    pub fn replace_device(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        self.renderer = egui_wgpu::Renderer::new(device, format, egui_wgpu::RendererOptions::default());
        self.kept = None;
        self.textures.clear();
        self.brand = None;
        if self.ctx.cumulative_pass_nr() > 0 {
            let atlas = self.ctx.fonts(|fonts| fonts.image());
            self.textures.set.entry(egui::TextureId::default()).or_default().push(egui::epaint::ImageDelta::full(atlas, egui::epaint::TextureAtlas::texture_options()));
        }
    }

    pub fn restyle(&mut self, tokens: &Tokens, styles: &FamilyStyles, reduced: bool) {
        self.kept = None;
        let style = crate::style::egui_style(tokens, styles, reduced);
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            self.ctx.set_style_of(theme, style.clone());
        }
        self.ctx.set_theme(if tokens.mode == scene_style::Mode::Dark { egui::Theme::Dark } else { egui::Theme::Light });
        self.kit = Kit::new(tokens, styles, reduced);
    }

    pub fn refont(&mut self, families: &scene_text::Families) {
        self.kept = None;
        let catalogue = families.iter().any(Option::is_some).then(scene_text::Catalogue::system);
        self.ctx.set_fonts(crate::style::fonts_for(families, catalogue.as_deref()));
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
        self.mirror.tree()
    }

    pub fn work(&self) -> crate::kept::Work {
        self.work
    }

    pub fn painted(&self) -> &[egui::ClippedPrimitive] {
        self.kept.as_ref().map_or(&self.primitives, |kept| &kept.primitives)
    }

    fn keep(&mut self, shown: &Shown<'_>, frame: crate::kept::Frame, ppp: f32) -> Option<Out> {
        let Self { ctx, kept, seen, work, published, mirror, time, fresh, .. } = self;
        let held = kept.as_mut()?;
        if !held.quiet || held.due.is_some_and(|due| due <= *time) || !held.inputs.same(shown, frame, ctx.pointer_hover_pos()) {
            return None;
        }
        let now = crate::kept::Now::of(shown.app.sample());
        let mut redrawn = Vec::new();
        for (at, piece) in held.pieces.iter().enumerate() {
            let drawn = piece.piece.draw(ctx, now);
            work.shaped += u32::try_from(drawn.texts.len()).unwrap_or(u32::MAX);
            if drawn.shapes != piece.shapes || drawn.node != piece.node {
                if !seen.knows(crate::kept::glyphs(frame.pixels_per_point * frame.zoom, &drawn.texts)) {
                    return None;
                }
                redrawn.push((at, drawn));
            }
        }
        let mut nodes = Vec::new();
        for (at, drawn) in redrawn {
            let clip = held.pieces[at].clip;
            work.tessellated += u32::try_from(drawn.shapes.len()).unwrap_or(u32::MAX);
            let clipped = drawn.shapes.iter().cloned().map(|shape| egui::epaint::ClippedShape { clip_rect: clip, shape }).collect();
            let primitives = ctx.tessellate(clipped, frame.pixels_per_point);
            if let Some((id, patch)) = &drawn.node
                && let Some(node) = held.patched(*id, patch)
            {
                nodes.push(node);
            }
            held.splice(at, primitives, drawn.shapes, drawn.node);
        }
        if let Some(area) = held.area {
            let patch = published.publish(shown.semantics, area, ppp);
            nodes.extend(patch.nodes);
            if let (Some(groups), Some(region)) = (patch.groups, held.region.as_mut()) {
                region.set_children(groups);
                nodes.push((crate::access::region().accesskit_id(), region.clone()));
            }
        }
        work.nodes = u32::try_from(nodes.len()).unwrap_or(u32::MAX);
        let accesskit_update = (!nodes.is_empty()).then(|| egui::accesskit::TreeUpdate { nodes, tree: None, tree_id: egui::accesskit::TreeId::ROOT, focus: held.focus });
        if let Some(update) = &accesskit_update {
            mirror.apply(update);
        }
        *fresh = true;
        let platform = egui::PlatformOutput { cursor_icon: held.cursor, accesskit_update, ..Default::default() };
        Some(Out { acts: Vec::new(), scroll: 0.0, repaint: held.due.map(|due| (due - *time).max(0.0)), central: held.central, typing: held.typing, platform })
    }

    #[expect(clippy::too_many_arguments, reason = "one frame's whole input to the chrome, each part from a different owner")]
    pub fn run(&mut self, shown: &Shown<'_>, events: Vec<egui::Event>, size: crate::shell::Pixels, pixels_per_point: f32, zoom: f32, dt: f64, focused: bool) -> Out {
        self.time += dt;
        if self.ctx.zoom_factor() != zoom {
            self.ctx.set_zoom_factor(zoom);
        }
        self.work = crate::kept::Work::default();
        let frame = crate::kept::Frame { size, pixels_per_point, zoom, focused };
        let keepable = crate::kept::Inputs::keepable(shown) && self.brand.is_some() && !self.focus_search && self.scroll_by == 0.0 && !kit_ui::any_popover_open(&self.ctx);
        if events.is_empty()
            && keepable
            && let Some(out) = self.keep(shown, frame, pixels_per_point * zoom)
        {
            return out;
        }
        self.kept = None;
        let mut access_acts = Vec::new();
        if let Some(area) = self.area {
            self.published.acts(shown.semantics, area, pixels_per_point * zoom, &events, &mut access_acts);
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
        let mut acts = access_acts;
        let mut central = screen;
        if std::mem::take(&mut self.focus_search) {
            self.ctx.memory_mut(|memory| memory.request_focus(search_id()));
        }
        let kit = self.kit.clone();
        if self.brand.is_none() {
            self.brand = crate::brand::mark().map(|image| self.ctx.load_texture("brand mark", image, egui::TextureOptions::LINEAR));
        }
        let brand = self.brand.as_ref().map(egui::TextureHandle::id);
        let search = &mut self.search;
        let drafts = &mut self.drafts;
        let scroll_by = std::mem::take(&mut self.scroll_by);
        let mut scroll = 0.0;
        let output = self.ctx.run_ui(raw, |ui| {
            let app = shown.app;
            if let Some(header) = shown.header {
                crate::components::picker::store_flag_reasons(ui.ctx(), header.flag_reasons.clone());
                crate::components::picker::store_countries_status(ui.ctx(), header.pending, header.error.clone());
            }
            let sidebar_setting = app.settings().value().sidebar;
            let typing = ui.ctx().memory(|memory| memory.focused()).is_some_and(|id| egui::text_edit::TextEditState::load(ui.ctx(), id).is_some());
            if !typing && ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::B)) {
                acts.push(sidebar_shown(app, !sidebar_setting.shown));
            }
            let preferred = ui.ctx().data(|data| data.get_temp::<f32>(rail_id())).unwrap_or(f32::from(sidebar_setting.width));
            let layout = chrome_layout(&kit.c, screen.width(), sidebar_setting.shown, preferred);
            let mut side = SideInput { shown, brand, search, peeking: false };
            if layout.sidebar_width > 0.0 {
                egui::Panel::left("sidebar").exact_size(layout.sidebar_width).resizable(false).frame(chrome_frame(&kit)).show(ui, |ui| {
                    let full = ui.max_rect();
                    sidebar_frame(ui, &kit, full, &mut side, &mut acts);
                });
            } else {
                peek(ui, &kit, screen, preferred, &mut side, &mut acts);
            }
            egui::Panel::top("header").exact_size(layout.header_height).resizable(false).frame(chrome_frame(&kit)).show(ui, |ui| header(ui, &kit, shown, layout.slider_min_width, &mut acts));
            notices(ui, shown, &kit, &mut acts);
            let analytics = app.location() == Location::Analytics && app.campaigns().shown().is_some();
            let empty_analytics = analytics && app.pages().placements().is_empty();
            let response = egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| match app.location() {
                Location::Settings(section) => crate::settings_page::page(ui, &kit, app, section, (shown.diagnostics, shown.draft_refused, &shown.map_inputs, shown.fonts, shown.encoders), drafts, &mut acts),
                Location::Analytics if analytics => {
                    let editing = crate::arrange::editing(app).is_some();
                    if empty_analytics {
                        empty_analytics_page(ui, &kit, editing, &mut acts);
                        central = ui.max_rect();
                    } else {
                        let (rect, offset) = grid(ui, shown.grid_height, scroll_by);
                        central = rect;
                        scroll = offset;
                        crate::access::join(ui, editing);
                        if let Some(tile) = shown.map_tile {
                            kit.busy(ui, tile);
                        }
                    }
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
                let chooser = crate::arrange::CountryChooser { list: shown.header.map_or(&[][..], |header| &header.list), flags: shown.country_flags, rows: shown.row_choices, shown: shown.header.and_then(|header| header.chosen.as_ref().or(header.player.as_ref())).map(|country| country.tag.as_str()) };
                crate::arrange::overlays(&ctx, &kit, app, shown.spots, central, shown.cells.as_ref(), shown.unavailable, &chooser, shown.icon_menu, shown.pointer, &mut acts);
                if crate::arrange::editing(app).is_none() {
                    for (at, (tip, anchor)) in shown.tooltips.iter().enumerate() {
                        kit_ui::tooltip(&ctx, &kit, egui::Id::new(("tooltip", at)), tip, *anchor, &|art| shown.tooltip_art.get(&art.handle).copied());
                    }
                }
            } else {
                crate::popovers::page_task_overlay(&ctx, &kit, app, &mut acts);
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
                detail_modal(&ctx, &kit, (detail, shown.app.settings().value().typography.word_wrap), &mut acts);
            }
            let view = response.response.rect.size() * pixels_per_point * zoom;
            crate::export::dialog::draw(&ctx, &kit, app, &shown.export, Some([view.x.round() as u32, view.y.round() as u32]), &mut acts);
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
        let mut output = output;
        self.area = crate::access::joined(&self.ctx);
        let patch = match self.area {
            Some(area) => self.published.publish(shown.semantics, area, pixels_per_point * zoom),
            None => {
                self.published.clear();
                crate::access::Patch::default()
            }
        };
        let mut region = None;
        let mut nodes = HashMap::new();
        let mut focus = egui::accesskit::NodeId(0);
        if let Some(update) = output.platform_output.accesskit_update.as_mut() {
            let region_id = crate::access::region().accesskit_id();
            if self.area.is_some()
                && let Some((_, node)) = update.nodes.iter_mut().find(|(id, _)| *id == region_id)
            {
                node.set_children(self.published.groups().to_vec());
                region = Some(node.clone());
            }
            update.nodes.extend(patch.nodes);
            self.mirror.apply(update);
            self.work.nodes = u32::try_from(update.nodes.len()).unwrap_or(u32::MAX);
            focus = update.focus;
        }
        let atlas_rebuilt = output.textures_delta.set.iter().any(|(id, deltas)| *id == egui::TextureId::default() && deltas.iter().any(|delta| delta.pos.is_none()));
        if atlas_rebuilt {
            self.seen.forget();
        }
        let shapes = std::mem::take(&mut output.shapes);
        self.work.passes = u32::try_from(output.platform_output.num_completed_passes).unwrap_or(u32::MAX);
        self.work.shaped = u32::try_from(self.ctx.fonts(|fonts| fonts.num_galleys_in_cache())).unwrap_or(u32::MAX);
        self.work.tessellated = u32::try_from(shapes.len()).unwrap_or(u32::MAX);
        let ppp = output.pixels_per_point;
        let repaint = output.viewport_output.get(&egui::ViewportId::ROOT).map(|root| root.repaint_delay).filter(|delay| *delay < std::time::Duration::MAX).map(|delay| delay.as_secs_f64());
        let kept_pieces = match crate::kept::split(&self.ctx, shapes) {
            Ok(split) => {
                let mut primitives = Vec::new();
                let mut pieces = Vec::new();
                let now = crate::kept::Now::of(shown.app.sample());
                let mut statics = split.statics.into_iter();
                for (piece, clip, drawn_shapes) in split.pieces {
                    primitives.extend(self.ctx.tessellate(statics.next().unwrap_or_default(), ppp));
                    let start = primitives.len();
                    primitives.extend(self.ctx.tessellate(drawn_shapes.iter().cloned().map(|shape| egui::epaint::ClippedShape { clip_rect: clip, shape }).collect(), ppp));
                    let drawn = piece.draw(&self.ctx, now);
                    self.seen.learn(crate::kept::glyphs(pixels_per_point * zoom, &drawn.texts));
                    if let Some((id, _)) = &drawn.node
                        && let Some(node) = output.platform_output.accesskit_update.as_ref().and_then(|update| update.nodes.iter().find(|(at, _)| *at == id.accesskit_id()))
                    {
                        nodes.insert(*id, node.1.clone());
                    }
                    pieces.push(crate::kept::KeptPiece { piece, clip, shapes: drawn_shapes, range: start..primitives.len(), node: drawn.node });
                }
                for rest in statics {
                    primitives.extend(self.ctx.tessellate(rest, ppp));
                }
                Some((primitives, pieces))
            }
            Err(all) => {
                self.primitives = self.ctx.tessellate(all, ppp);
                None
            }
        };
        self.textures.append(output.textures_delta);
        self.screen = Some(egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point: ppp });
        self.fresh = true;
        if let Some((primitives, pieces)) = kept_pieces {
            if keepable {
                self.primitives.clear();
                self.kept = Some(crate::kept::Kept {
                    inputs: crate::kept::Inputs::of(shown, frame),
                    primitives,
                    pieces,
                    nodes,
                    region,
                    area: self.area,
                    focus,
                    cursor: output.platform_output.cursor_icon,
                    typing,
                    central,
                    due: repaint.map(|delay| self.time + delay),
                    quiet: acts.is_empty(),
                });
            } else {
                self.primitives = primitives;
            }
        }
        self.causes = self.ctx.repaint_causes().iter().map(|cause| cause.to_string()).collect();
        Out { acts, scroll, central, typing, repaint, platform: output.platform_output }
    }

    pub fn run_popout(&mut self, shown: &PopOutShown<'_>, events: Vec<egui::Event>, size: crate::shell::Pixels, pixels_per_point: f32, focused: bool) -> Out {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32) / pixels_per_point);
        let mut raw = egui::RawInput { screen_rect: Some(screen), focused, events, ..Default::default() };
        let viewport = raw.viewports.entry(egui::ViewportId::ROOT).or_default();
        viewport.native_pixels_per_point = Some(pixels_per_point);
        viewport.inner_rect = Some(screen);
        viewport.focused = Some(focused);
        let kit = self.kit.clone();
        let mut acts = Vec::new();
        let output = self.ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| match shown.map {
                Some(app_state::map::MapView::Failed { why, .. }) => {
                    if kit_ui::empty_state(
                        ui,
                        &kit,
                        egui::Id::new("pop-out map failed"),
                        kit_ui::EmptyState { icon: crate::icons::Icon::Alert, title: crate::map::COULD_NOT_OPEN, detail: why, action: Some((None, TRY_AGAIN)), error: true, dashed: false },
                    ) {
                        acts.push(Act::RetryMap);
                    }
                }
                Some(app_state::map::MapView::Creating { .. }) | None => {
                    kit_ui::empty_state(
                        ui,
                        &kit,
                        egui::Id::new("pop-out map creating"),
                        kit_ui::EmptyState { icon: crate::icons::Icon::Map, title: OPENING, detail: OPENING_DETAIL, action: None, error: false, dashed: false },
                    );
                }
                Some(_) => {
                    crate::access::graft(ui, shown.access.as_ref(), &mut acts);
                    if shown.loading {
                        kit.busy(ui, ui.max_rect());
                    }
                }
            });
        });
        self.kept = None;
        self.primitives = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        self.textures.append(output.textures_delta);
        self.screen = Some(egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point: output.pixels_per_point });
        self.fresh = true;
        let repaint = output.viewport_output.get(&egui::ViewportId::ROOT).map(|root| root.repaint_delay).filter(|delay| *delay < std::time::Duration::MAX).map(|delay| delay.as_secs_f64());
        Out { acts, scroll: 0.0, central: screen, typing: None, repaint, platform: output.platform_output }
    }

    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder) -> Vec<wgpu::CommandBuffer> {
        for (id, deltas) in self.textures.set.drain() {
            for delta in deltas {
                self.renderer.update_texture(device, queue, id, &delta);
            }
        }
        let Some(screen) = self.screen.as_ref().filter(|_| self.fresh) else { return Vec::new() };
        let primitives = self.kept.as_ref().map_or(&self.primitives, |kept| &kept.primitives);
        self.renderer.update_buffers(device, queue, encoder, primitives, screen)
    }

    pub fn render(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        if std::mem::take(&mut self.fresh)
            && let Some(screen) = &self.screen
        {
            let primitives = self.kept.as_ref().map_or(&self.primitives, |kept| &kept.primitives);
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
            self.renderer.render(&mut pass.forget_lifetime(), primitives, screen);
        }
        for id in self.textures.free.drain() {
            self.renderer.free_texture(&id);
        }
    }
}

pub fn header_country(ui: &mut egui::Ui, kit: &Kit, header: &HeaderShown, flags: &BTreeMap<Arc<str>, egui::TextureId>, container_width: f32, acts: &mut Vec<Act>) {
    use app_state::country::HeaderEvent;
    use crate::components::picker::{self, FlagLook, HeaderTrigger, PickerAction, PickerConfig};
    use crate::header::{FIND_COUNTRY, FOLLOW_PLAYER, HEADER, PLAYER, SEARCH_COUNTRIES};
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
            Some(name) => (name, None, None),
            None => {
                if let Some(why) = &country.name_missing {
                    crate::missing::met("Country names", why, None);
                }
                (country.tag.as_str(), None, None)
            }
        },
        None => (PLAYER, None, None),
    };
    let flag_look = match (header.shield, &header.flag) {
        (Some(shield), _) => Some(FlagLook::Shield(shield)),
        (None, Some(Ok(texture))) => Some(FlagLook::Loaded(*texture)),
        (None, Some(Err(why))) => Some(FlagLook::Missing {
            tag: shown_country.map_or("", |country| country.tag.as_str()),
            reason: Some(why.as_str()),
        }),
        (None, None) if shown_country.is_some() => Some(FlagLook::Pending),
        (None, None) => None,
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
            .width(kit.c.header_picker_width)
            .padding(egui::Vec2::splat(kit.c.picker_pad))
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
                    max_height: kit.c.picker_list_max_height,
                    multi: false,
                    loading: header.pending && header.list.is_empty(),
                    error: header.error.as_deref(),
                    empty_message: "No countries at this date.",
                    no_match: &|query| format!("{query} isn’t in this recording at this date."),
                    gone: &gone_notes,
                    autofocus_search: true,
                    retry: true,
                },
                &entries,
                flags,
            );
            if let Some(action) = picked {
                match action {
                    PickerAction::Retry => acts.push(Act::RetryCountries),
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

pub const SETTINGS: &str = "Settings";
pub const CAMPAIGN_MAP: &str = "Campaign map";
pub const ANALYTICS: &str = "Analytics";
pub const CAMPAIGNS: &str = "Campaigns";
pub const LIBRARY: &str = "Library";
pub const HIDE_SIDEBAR: &str = "Hide sidebar";
pub const KEEP_SIDEBAR: &str = "Keep the sidebar shown";
pub const RESIZE_SIDEBAR: &str = "Resize sidebar";
pub const PAGE_ACTIONS: &str = "Page actions";
const SEARCH_KEY: &str = "/";

fn rail_id() -> egui::Id {
    egui::Id::new("sidebar rail width")
}

fn page_menu_id() -> egui::Id {
    egui::Id::new("sidebar page menu")
}

pub fn chrome_fill(kit: &Kit) -> egui::Color32 {
    crate::style::chrome_fill(&kit.tokens)
}

fn chrome_frame(kit: &Kit) -> egui::Frame {
    egui::Frame::new().fill(chrome_fill(kit))
}

fn from_left(x: f32, middle: f32, size: egui::Vec2) -> egui::Rect {
    egui::Align2::LEFT_CENTER.anchor_size(egui::pos2(x, middle), size)
}

fn from_right(x: f32, middle: f32, size: egui::Vec2) -> egui::Rect {
    egui::Align2::RIGHT_CENTER.anchor_size(egui::pos2(x, middle), size)
}

fn icon_slot(kit: &Kit, x: f32, middle: f32) -> egui::Rect {
    let slot = from_left(x, middle, egui::Vec2::splat(kit.c.nav_icon_size));
    egui::Rect::from_center_size(slot.center(), egui::Vec2::splat(kit.c.nav_glyph_size))
}

fn dot(ui: &egui::Ui, kit: &Kit, at: egui::Pos2) {
    let c = &kit.c;
    ui.painter().rect_filled(egui::Rect::from_center_size(at, egui::Vec2::splat(c.campaign_dot_size)), kit.radius(c.round_radius), kit.ink(c.primary_band));
}

fn hairline(ui: &egui::Ui, kit: &Kit, band: egui::Rect, role: scene_style::ColourRole) {
    ui.painter().rect_filled(band, 0.0, kit.ink(role));
}

fn changed_settings(app: &App, change: impl FnOnce(&mut app_state::settings::Settings)) -> Act {
    let mut next = app.settings().value().clone();
    change(&mut next);
    Act::app(AppEvent::Settings(next))
}

fn sidebar_shown(app: &App, shown: bool) -> Act {
    changed_settings(app, |settings| settings.sidebar.shown = shown)
}

fn label_galley(ui: &egui::Ui, kit: &Kit, text: &str, font: TypeRole, ink: egui::Color32, strong: bool, width: f32) -> Arc<egui::Galley> {
    let spec = kit.tokens.type_scale.get(font);
    let weight = if strong { kit.tokens.type_scale.get(kit.c.nav_strong_font).weight } else { spec.weight };
    let rich = egui::RichText::new(text).font(kit.font(font)).color(ink).variation(b"wght", f32::from(weight)).extra_letter_spacing(spec.tracking);
    egui::WidgetText::from(rich).into_galley(ui, Some(egui::TextWrapMode::Truncate), width.max(0.0), egui::TextStyle::Body)
}

fn fit_left(ui: &egui::Ui, kit: &Kit, text: &str, font: TypeRole, width: f32) -> String {
    let measure = |text: &str| ui.painter().layout_no_wrap(text.to_owned(), kit.font(font), egui::Color32::WHITE).size().x;
    if measure(text) <= width {
        return text.to_owned();
    }
    let starts: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    let (mut fits, mut over) = (starts.len(), 0);
    while fits - over > 1 {
        let mid = usize::midpoint(over, fits);
        if measure(&format!("…{}", &text[starts[mid]..])) <= width {
            fits = mid;
        } else {
            over = mid;
        }
    }
    starts.get(fits).map_or_else(|| "…".to_owned(), |&at| format!("…{}", &text[at..]))
}

fn focus_inset(ui: &egui::Ui, kit: &Kit, rect: egui::Rect, radius: egui::CornerRadius) {
    ui.painter().rect_stroke(rect, radius, egui::Stroke::new(kit.c.focus_stroke, kit.ink(kit.c.focus_line)), egui::StrokeKind::Inside);
}

fn row_band(kit: &Kit, response: &egui::Response, current: bool) -> Option<scene_style::ColourRole> {
    let c = &kit.c;
    if response.is_pointer_button_down_on() {
        Some(c.button_press_band)
    } else if current {
        Some(c.row_selected_band)
    } else if response.hovered() || response.has_focus() {
        Some(c.row_hover_band)
    } else {
        None
    }
}

pub(crate) fn nav_row(ui: &mut egui::Ui, kit: &Kit, icon: crate::icons::Icon, label: &str, current: bool) -> egui::Response {
    nav_row_sense(ui, kit, icon, label, current, egui::Sense::click())
}

fn nav_row_sense(ui: &mut egui::Ui, kit: &Kit, icon: crate::icons::Icon, label: &str, current: bool, sense: egui::Sense) -> egui::Response {
    let c = &kit.c;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), c.nav_row_height), sense);
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label);
        info.selected = Some(current);
        info
    });
    let radius = kit.radius(c.control_radius);
    let band = row_band(kit, &response, current);
    if let Some(band) = band {
        ui.painter().rect_filled(rect, radius, kit.ink(band));
    }
    if current {
        let bar = egui::Rect::from_min_max(egui::pos2(rect.left(), rect.top() + c.nav_bar_inset), egui::pos2(rect.left() + c.nav_bar_width, rect.bottom() - c.nav_bar_inset));
        ui.painter().rect_filled(bar, kit.radius(c.round_radius), kit.ink(c.primary_band));
    }
    let ink = if band.is_some() { kit.ink(c.row_ink) } else { kit.ink(c.quiet_ink) };
    crate::icons::paint(ui.painter(), icon_slot(kit, rect.left() + c.nav_row_pad_x, rect.center().y), icon, ink);
    let x = rect.left() + c.nav_row_pad_x + c.nav_icon_size + c.nav_row_gap;
    let galley = label_galley(ui, kit, label, c.nav_font, ink, current, rect.right() - c.nav_row_pad_x - x);
    ui.painter().galley(from_left(x, rect.center().y, galley.size()).min, galley, ink);
    if response.has_focus() {
        focus_inset(ui, kit, rect, radius);
    }
    response
}

struct Group {
    toggled: bool,
    added: bool,
}

fn nav_group(ui: &mut egui::Ui, kit: &Kit, label: &str, open: Option<bool>, add: Option<&str>) -> Group {
    let c = &kit.c;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), c.nav_group_height), egui::Sense::hover());
    let galley = label_galley(ui, kit, label, c.nav_group_font, kit.ink(c.group_ink), true, rect.width() - c.nav_row_pad_x - c.nav_action_size - c.nav_action_size);
    ui.painter().galley(from_left(rect.left() + c.nav_row_pad_x, rect.center().y, galley.size()).min, galley, kit.ink(c.group_ink));
    let mut group = Group { toggled: false, added: false };
    let mut right = rect.right();
    let mut slot = |ui: &mut egui::Ui, icon, glyph, name: &str| {
        let at = from_right(right, rect.center().y, egui::Vec2::splat(c.nav_action_size));
        right = at.left();
        ui.put(at, |ui: &mut egui::Ui| crate::icons::button(ui, kit, icon, c.nav_action_size, glyph, name, true)).clicked()
    };
    if let Some(open) = open {
        let (icon, verb) = if open { (crate::icons::Icon::ChevronDown, "Collapse") } else { (crate::icons::Icon::ChevronRight, "Expand") };
        group.toggled = slot(ui, icon, c.nav_chevron_size, &format!("{verb} {label}"));
    }
    if let Some(name) = add {
        group.added = slot(ui, crate::icons::Icon::Plus, c.nav_action_glyph_size, name);
    }
    group
}

enum Lead {
    Flag(egui::TextureId),
    Icon(crate::icons::Icon),
}

struct Two<'a> {
    lead: Lead,
    title: &'a str,
    spoken: Option<&'a str>,
    detail: Option<&'a str>,
    current: bool,
    dot: bool,
    action: Option<(crate::icons::Icon, String)>,
}

fn two_line_row(ui: &mut egui::Ui, kit: &Kit, row: &Two<'_>) -> (egui::Response, bool) {
    let c = &kit.c;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), c.campaign_row_height), egui::Sense::click());
    let title = row.spoken.unwrap_or(row.title).to_owned();
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title.as_str());
        info.selected = Some(row.current);
        info
    });
    let action = row.action.as_ref().map(|(icon, name)| {
        let at = from_right(rect.right() - kit.space(SpaceRole::Xs), rect.center().y, egui::Vec2::splat(c.nav_action_size));
        let id = response.id.with("action");
        let pressed = ui.interact(at, id, egui::Sense::click());
        pressed.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name.as_str()));
        (at, pressed, *icon, name)
    });
    let lit = response.hovered() || response.has_focus() || action.as_ref().is_some_and(|(_, pressed, ..)| pressed.hovered() || pressed.has_focus());
    let radius = kit.radius(c.control_radius);
    let band = row_band(kit, &response, row.current).or_else(|| lit.then_some(c.row_hover_band));
    if let Some(band) = band {
        ui.painter().rect_filled(rect, radius, kit.ink(band));
    }
    let lead_box = from_left(rect.left() + c.nav_row_pad_x, rect.center().y, egui::Vec2::splat(c.nav_icon_size));
    match row.lead {
        Lead::Flag(texture) => {
            let flag = egui::Rect::from_center_size(lead_box.center(), egui::vec2(c.campaign_flag_width, c.campaign_flag_height));
            ui.painter().image(texture, flag, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        }
        Lead::Icon(icon) => crate::icons::paint(ui.painter(), egui::Rect::from_center_size(lead_box.center(), egui::Vec2::splat(c.nav_glyph_size)), icon, kit.ink(c.quiet_ink)),
    }
    let x = rect.left() + c.nav_row_pad_x + c.nav_icon_size + c.nav_row_gap;
    let trailing = if row.action.is_some() || row.dot { c.nav_action_size + kit.space(SpaceRole::Xs) } else { c.nav_row_pad_x };
    let width = rect.right() - trailing - x;
    let name = label_galley(ui, kit, row.title, c.nav_font, kit.ink(c.row_ink), false, width);
    let name_height = name.size().y;
    let detail = row.detail.map(|detail| {
        let text = fit_left(ui, kit, detail, c.nav_detail_font, width);
        label_galley(ui, kit, &text, c.nav_detail_font, kit.ink(c.quiet_ink), false, width)
    });
    let total = name_height + detail.as_ref().map_or(0.0, |detail| detail.size().y);
    let top = from_left(x, rect.center().y, egui::vec2(width, total)).top();
    ui.painter().galley(egui::pos2(x, top), name, kit.ink(c.row_ink));
    if let Some(detail) = detail {
        ui.painter().galley(egui::pos2(x, top + name_height), detail, kit.ink(c.quiet_ink));
    }
    let mut acted = false;
    if let Some((at, pressed, icon, name)) = action {
        if lit {
            crate::icons::paint(ui.painter(), egui::Rect::from_center_size(at.center(), egui::Vec2::splat(c.nav_action_glyph_size)), icon, if pressed.hovered() { kit.ink(c.row_ink) } else { kit.ink(c.quiet_ink) });
        } else if row.dot {
            dot(ui, kit, at.center());
        }
        if pressed.has_focus() {
            focus_inset(ui, kit, at, radius);
        }
        acted = pressed.on_hover_text(name.as_str()).clicked();
    } else if row.dot {
        dot(ui, kit, from_right(rect.right() - kit.space(SpaceRole::Xs), rect.center().y, egui::Vec2::splat(c.nav_action_size)).center());
    }
    if response.has_focus() {
        focus_inset(ui, kit, rect, radius);
    }
    (response, acted)
}

struct SideInput<'s, 'a> {
    shown: &'s Shown<'a>,
    brand: Option<egui::TextureId>,
    search: &'s mut String,
    peeking: bool,
}

fn sidebar_frame(ui: &mut egui::Ui, kit: &Kit, full: egui::Rect, side: &mut SideInput<'_, '_>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let app = side.shown.app;
    let brand_rect = egui::Rect::from_min_size(full.min, egui::vec2(full.width(), c.header_height));
    brand(ui, kit, brand_rect, side.brand, side.peeking, app, acts);
    let footer = egui::Rect::from_min_max(egui::pos2(full.left(), full.bottom() - c.sidebar_footer_height), full.max);
    let body = egui::Rect::from_min_max(egui::pos2(full.left(), brand_rect.bottom()), egui::pos2(full.right(), footer.top())).shrink(c.sidebar_pad);
    ui.scope_builder(egui::UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Min)).id_salt("sidebar body"), |ui| {
        ui.set_clip_rect(body.expand(c.focus_stroke));
        ui.spacing_mut().item_spacing.y = 0.0;
        match app.location() {
            Location::Settings(_) => crate::settings_page::nav(ui, kit, app, acts),
            Location::Map | Location::Analytics => sidebar(ui, kit, side.shown, side.search, acts),
        }
    });
    let gear = from_left(footer.left() + c.sidebar_pad, footer.center().y, egui::Vec2::splat(c.gear_size));
    if ui.put(gear, |ui: &mut egui::Ui| crate::icons::button(ui, kit, crate::icons::Icon::Settings, c.gear_size, c.gear_glyph_size, SETTINGS, true)).clicked() {
        acts.push(Act::app(AppEvent::Go(Location::Settings(app_state::app::Section::Folders))));
    }
    crate::update_entry::draw(ui, kit, gear.translate(egui::vec2(c.gear_size + c.button_gap, 0.0)), app, acts);
    if !side.peeking {
        rail(ui, kit, full, app, acts);
    }
}

fn brand(ui: &mut egui::Ui, kit: &Kit, rect: egui::Rect, mark: Option<egui::TextureId>, peeking: bool, app: &App, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let mark_rect = from_left(rect.left() + c.brand_pad_left, rect.center().y, egui::Vec2::splat(c.brand_mark_size));
    if let Some(texture) = mark {
        ui.painter().image(texture, mark_rect, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
    }
    let x = mark_rect.right() + c.brand_gap;
    let button = from_right(rect.right() - c.brand_pad_right, rect.center().y, egui::Vec2::splat(c.nav_action_size));
    let word = label_galley(ui, kit, app_name(), c.brand_font, kit.ink(c.row_ink), true, button.left() - x);
    let word_rect = from_left(x, rect.center().y, word.size());
    ui.painter().galley(word_rect.min, word, kit.ink(c.row_ink));
    ui.interact(word_rect, egui::Id::new("brand"), egui::Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, app_name()));
    let name = if peeking { KEEP_SIDEBAR } else { HIDE_SIDEBAR };
    if ui.put(button, |ui: &mut egui::Ui| crate::icons::button(ui, kit, crate::icons::Icon::Sidebar, c.nav_action_size, c.nav_action_glyph_size, name, true)).clicked() {
        acts.push(sidebar_shown(app, peeking));
    }
    hairline(ui, kit, egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - c.control_stroke), rect.max), c.divider_line);
}

fn rail(ui: &mut egui::Ui, kit: &Kit, panel: egui::Rect, app: &App, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let (least, most) = sidebar_widths();
    let area = egui::Rect::from_x_y_ranges(panel.right() - c.rail_width..=panel.right(), panel.y_range());
    let id = egui::Id::new("sidebar rail");
    let response = ui.interact(area, id, egui::Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    let width = panel.width();
    response.widget_info(|| egui::WidgetInfo::slider(true, f64::from(width), RESIZE_SIDEBAR));
    let commit = |acts: &mut Vec<Act>, wanted: f32| {
        let wanted = wanted.clamp(least, most).round() as u16;
        if wanted != app.settings().value().sidebar.width {
            acts.push(changed_settings(app, |settings| settings.sidebar.width = wanted));
        }
    };
    if response.dragged()
        && let Some(at) = ui.input(|input| input.pointer.interact_pos())
    {
        ui.data_mut(|data| data.insert_temp(rail_id(), (at.x - panel.left()).clamp(least, most)));
    }
    if response.drag_stopped()
        && let Some(wanted) = ui.data_mut(|data| data.remove_temp::<f32>(rail_id()))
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
        ui.memory_mut(|memory| memory.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
        let pressed: Vec<(egui::Key, bool)> = ui.input(|input| {
            input
                .events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, modifiers.shift)),
                    _ => None,
                })
                .collect()
        });
        for (key, shift) in pressed {
            let step = if shift { c.rail_step_large } else { c.rail_step };
            match key {
                egui::Key::ArrowLeft => commit(acts, width - step),
                egui::Key::ArrowRight => commit(acts, width + step),
                egui::Key::Home => commit(acts, least),
                egui::Key::End => commit(acts, most),
                _ => {}
            }
        }
    }
    let line = if response.has_focus() {
        Some(c.rail_focus_stroke)
    } else if response.hovered() || response.dragged() {
        Some(c.control_stroke)
    } else {
        None
    };
    if let Some(stroke) = line {
        hairline(ui, kit, egui::Rect::from_min_max(egui::pos2(panel.right() - stroke, panel.top()), panel.max), c.guide_line);
    }
}

fn peek(ui: &mut egui::Ui, kit: &Kit, screen: egui::Rect, preferred: f32, side: &mut SideInput<'_, '_>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let ctx = ui.ctx().clone();
    let (least, most) = sidebar_widths();
    let panel = egui::Rect::from_min_size(screen.min, egui::vec2(preferred.clamp(least, most).min(screen.width()), screen.height()));
    let edge = egui::Rect::from_min_size(screen.min, egui::vec2(c.peek_edge, screen.height()));
    let key = egui::Id::new("sidebar peek");
    let now = ctx.input(|input| input.time);
    let pointer = ctx.pointer_hover_pos();
    let until = ctx.data(|data| data.get_temp::<f64>(key));
    let over_edge = pointer.is_some_and(|at| edge.contains(at));
    let over_panel = pointer.is_some_and(|at| panel.contains(at));
    let open = over_edge || until.is_some_and(|until| over_panel || now < until);
    if !open {
        ctx.data_mut(|data| data.remove_temp::<f64>(key));
        return;
    }
    let close = std::time::Duration::from_millis(u64::from(c.peek_close_ms));
    if over_edge || over_panel {
        ctx.data_mut(|data| data.insert_temp(key, now + close.as_secs_f64()));
    }
    ctx.request_repaint_after(close);
    side.peeking = true;
    egui::Area::new(key).order(egui::Order::Foreground).fixed_pos(panel.min).constrain(false).show(&ctx, |ui| {
        ui.painter().rect_filled(panel, 0.0, chrome_fill(kit));
        ui.painter().vline(panel.right(), panel.y_range(), egui::Stroke::new(c.control_stroke, kit.ink(c.divider_line)));
        ui.set_min_size(panel.size());
        sidebar_frame(ui, kit, panel, side, acts);
    });
}

pub fn app_name() -> &'static str {
    "BattlePlan"
}

fn setup_note(ui: &mut egui::Ui, kit: &Kit) -> egui::Response {
    let c = &kit.c;
    let width = ui.available_width().max(c.popover_min_size);
    let pad_x = c.nav_row_pad_x;
    let pad_y = kit.space(SpaceRole::Sm);
    let text_max = (width - pad_x - pad_x - c.nav_action_glyph_size - c.nav_chevron_size - c.nav_row_gap - c.nav_row_gap).max(c.menu_row_text_min_width);
    let galley = ui.painter().layout(SETUP_NOTE.to_owned(), kit.font(c.nav_detail_font), kit.ink(c.row_ink), text_max);
    let height = (galley.size().y + pad_y + pad_y).max(c.nav_row_height);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, SETUP_NOTE));
    let radius = kit.radius(c.control_radius);
    let fill = if response.is_pointer_button_down_on() {
        kit.ink(c.button_press_band)
    } else if response.hovered() || response.has_focus() {
        kit.ink(c.placeholder_band)
    } else {
        kit.ink(c.row_hover_band)
    };
    ui.painter().rect(rect, radius, fill, egui::Stroke::new(c.control_stroke, kit.faded(c.guide_line, c.edit_line_opacity)), egui::StrokeKind::Inside);
    let left_icon = from_left(rect.left() + pad_x, rect.center().y, egui::Vec2::splat(c.nav_action_glyph_size));
    crate::icons::paint(ui.painter(), left_icon, crate::icons::Icon::Folder, kit.ink(c.guide_line));
    let text_x = left_icon.right() + c.nav_row_gap;
    let text_pos = egui::pos2(text_x, rect.center().y - f32::midpoint(galley.size().y, 0.0));
    ui.painter().galley(text_pos, galley, kit.ink(c.row_ink));
    let right_icon = from_right(rect.right() - pad_x, rect.center().y, egui::Vec2::splat(c.nav_chevron_size));
    crate::icons::paint(ui.painter(), right_icon, crate::icons::Icon::ChevronRight, kit.ink(c.quiet_ink));
    if response.has_focus() {
        focus_inset(ui, kit, rect, radius);
    }
    response
}

fn sidebar(ui: &mut egui::Ui, kit: &Kit, shown: &Shown<'_>, search: &mut String, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let app = shown.app;
    if nav_row(ui, kit, crate::icons::Icon::Map, CAMPAIGN_MAP, app.location() == Location::Map).clicked() {
        acts.push(Act::app(AppEvent::Go(Location::Map)));
    }
    ui.add_space(c.sidebar_pad);
    let open_id = egui::Id::new("sidebar analytics open");
    let open = ui.data_mut(|data| *data.get_persisted_mut_or(open_id, true));
    let group = nav_group(ui, kit, ANALYTICS, Some(open), Some(crate::arrange::ADD_PAGE));
    if group.toggled {
        ui.data_mut(|data| data.insert_persisted(open_id, !open));
    }
    if group.added {
        acts.push(Act::app(AppEvent::Pages(PagesEvent::AddPage)));
    }
    let rest_id = egui::Id::new("sidebar below pages");
    if open {
        let rest = ui.data(|data| data.get_temp::<f32>(rest_id));
        pages(ui, kit, app, rest, acts);
    }
    let below = ui.cursor().top();
    let resolved = app.folders();
    if resolved.game.is_none() || resolved.user.is_none() {
        ui.add_space(c.sidebar_pad);
        if setup_note(ui, kit).clicked() {
            acts.push(Act::app(AppEvent::Go(Location::Settings(app_state::app::Section::Folders))));
        }
    }
    ui.add_space(c.sidebar_pad);
    if nav_group(ui, kit, CAMPAIGNS, None, Some(OPEN_RECORDING)).added {
        acts.push(Act::PickRecording);
    }
    crate::library_controls::edit_line(ui, kit, app, acts);
    let (entered, field) = search_row(ui, kit, search);
    let shelf_id = egui::Id::new("library shelf");
    let shelf = ui.data(|data| data.get_temp::<usize>(shelf_id)).unwrap_or(app_state::library::FIRST_SHELF);
    let mut found = find_campaigns(app, search, shelf);
    if let Some(sole) = &found.sole {
        ui.ctx().accesskit_node_builder(field, |node| {
            node.set_description(sole.spoken());
            node.set_keyboard_shortcut("Enter");
        });
    }
    if entered && let Some(sole) = found.sole.take() {
        acts.push(Act::app(match sole.enter {
            app_state::library::Enter::Show(role) => AppEvent::Show(role),
            app_state::library::Enter::Open(path) => AppEvent::Open(path),
        }));
        search.clear();
        found = find_campaigns(app, search, shelf);
    }
    campaigns(ui, kit, app, &found.open, shown.header, shown.recording, acts);
    ui.add_space(c.sidebar_pad);
    if library(ui, kit, app, search, &found, acts) {
        ui.data_mut(|data| data.insert_temp(shelf_id, shelf + app_state::library::MORE_SHELF));
    }
    crate::library_controls::menus(ui.ctx(), kit, app, shown.header.map_or(&[][..], |header| &header.list), shown.country_flags, acts);
    let rest = (ui.min_rect().bottom() - below).max(0.0);
    if ui.data(|data| data.get_temp::<f32>(rest_id)).is_none_or(|was| (was - rest).abs() >= 1.0) {
        ui.data_mut(|data| data.insert_temp(rest_id, rest));
        ui.ctx().request_repaint();
    }
}

fn pages_room(available: f32, rest: Option<f32>, ratio: f32, row: f32) -> f32 {
    let share = available * ratio;
    let free = rest.map_or(share, |rest| available - rest);
    free.max(share).max(row)
}

fn pages(ui: &mut egui::Ui, kit: &Kit, app: &App, rest: Option<f32>, acts: &mut Vec<Act>) {
    use app_state::pages::Shift;
    let document = app.pages().document();
    let ctx = ui.ctx().clone();
    let menu = page_menu_id();
    let most = pages_room(ui.available_height(), rest, kit.c.nav_pages_height_ratio, kit.c.nav_row_height);
    egui::ScrollArea::vertical().id_salt("sidebar pages").max_height(most).auto_shrink([false, true]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut rows = Vec::with_capacity(document.pages.len());
        let mut lifted = None;
        for (at, page) in document.pages.iter().enumerate() {
            let on = app.location() == Location::Analytics && document.shown == page.id;
            let row = nav_row_sense(ui, kit, crate::catalogue::page_icon(&page.id), &page.label, on, egui::Sense::click_and_drag());
            if row.dragged() || row.drag_stopped() {
                lifted = Some((at, row.drag_stopped()));
            }
            rows.push(row.rect);
            if on && ctx.data_mut(|data| data.get_temp::<PageId>(menu.with("shown")).as_ref() != Some(&page.id)) {
                ctx.data_mut(|data| data.insert_temp(menu.with("shown"), page.id.clone()));
                row.scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
            }
            if row.clicked() {
                row.request_focus();
                acts.push(Act::app(AppEvent::Go(Location::Analytics)));
                if document.shown != page.id {
                    acts.push(Act::app(AppEvent::Pages(PagesEvent::Show(PageId(page.id.0.clone())))));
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
                    acts.push(Act::app(AppEvent::Pages(PagesEvent::BeginRename(page.id.clone()))));
                }
                if up {
                    acts.push(Act::app(AppEvent::Pages(PagesEvent::MovePage(page.id.clone(), Shift::Up))));
                }
                if down {
                    acts.push(Act::app(AppEvent::Pages(PagesEvent::MovePage(page.id.clone(), Shift::Down))));
                }
            }
            if let Some(anchor) = anchor {
                ctx.data_mut(|data| data.insert_temp(menu.with("page"), (page.id.clone(), anchor)));
                kit_ui::popover_open(&ctx, menu, Some(row.id));
            }
        }
        if let (Some((from, dropped)), Some(pointer), Some(last)) = (lifted, ctx.pointer_interact_pos(), rows.last()) {
            let gap = rows.iter().filter(|rect| rect.center().y < pointer.y).count();
            let to = if gap > from { gap - 1 } else { gap };
            if dropped && to != from {
                acts.push(Act::app(AppEvent::Pages(PagesEvent::MovePage(document.pages[from].id.clone(), Shift::To(to)))));
            } else if to != from {
                let y = rows.get(gap).map_or(last.bottom(), |rect| rect.top());
                ui.painter().hline(last.x_range(), y, egui::Stroke::new(kit.c.focus_stroke, kit.ink(kit.c.focus_line)));
            }
        }
    });
    if kit_ui::popover_is_open(&ctx, menu)
        && let Some((page, anchor)) = ctx.data(|data| data.get_temp::<(PageId, egui::Rect)>(menu.with("page")))
    {
        crate::popovers::page_actions(&ctx, kit, app, &page, menu, kit_ui::AnchorRect::of(anchor), acts);
    }
}

fn library_folder(app: &App) -> Option<&std::path::Path> {
    match app.library().state() {
        Listing::NoFolder => None,
        Listing::Reading { folder, .. } | Listing::Listed { folder, .. } | Listing::Failed { folder, .. } => Some(folder),
    }
}

fn campaign_name(app: &App, slot: &app_state::session::Slot) -> String {
    let name = slot.path().and_then(|path| path.file_stem()).map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    match slot.state() {
        Campaign::Open { recording, .. } => app.notes().value().of(&recording.id).and_then(|notes| notes.name.clone()).unwrap_or(name),
        _ => name,
    }
}

fn find_campaigns(app: &App, search: &str, shelf: usize) -> app_state::library::Found {
    let names: Vec<_> = app.campaigns().roles().map(|(role, slot)| (role, campaign_name(app, slot), slot.path().map(std::path::PathBuf::as_path))).collect();
    let open: Vec<_> = names.iter().map(|(role, name, path)| (*role, name.as_str(), *path)).collect();
    let entries = app.library().entries();
    let labels = entry_labels(entries, library_folder(app));
    let library: Vec<_> = labels.iter().map(String::as_str).zip(entries.iter().map(|entry| entry.path.as_path())).collect();
    app_state::library::find(search, &open, &library, app.library().read_once(), shelf)
}

fn search_row(ui: &mut egui::Ui, kit: &Kit, search: &mut String) -> (bool, egui::Id) {
    let c = &kit.c;
    let (rect, row) = ui.allocate_exact_size(egui::vec2(ui.available_width(), c.nav_row_height), egui::Sense::click());
    let id = search_id();
    let focused = ui.memory(|memory| memory.has_focus(id));
    if focused && !search.is_empty() && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        search.clear();
    }
    let radius = kit.radius(c.control_radius);
    if row.hovered() || focused {
        ui.painter().rect_filled(rect, radius, kit.ink(c.row_hover_band));
    }
    crate::icons::paint(ui.painter(), icon_slot(kit, rect.left() + c.nav_row_pad_x, rect.center().y), crate::icons::Icon::Search, kit.ink(c.quiet_ink));
    let kbd = from_right(rect.right() - kit.space(SpaceRole::Xs), rect.center().y, egui::Vec2::splat(c.nav_kbd_size));
    if search.is_empty() && !focused {
        ui.painter().rect_stroke(kbd, kit.radius(c.chip_radius), egui::Stroke::new(c.control_stroke, kit.ink(c.control_line)), egui::StrokeKind::Inside);
        let key = ui.painter().layout_no_wrap(SEARCH_KEY.to_owned(), kit.font(c.nav_detail_font), kit.ink(c.quiet_ink));
        ui.painter().galley(egui::Align2::CENTER_CENTER.anchor_size(kbd.center(), key.size()).min, key, kit.ink(c.quiet_ink));
    }
    let mut cleared = false;
    if !search.is_empty() {
        let clear = ui.interact(kbd, id.with("clear"), egui::Sense::click());
        clear.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, CLEAR_SEARCH));
        if clear.hovered() {
            ui.painter().rect_filled(kbd, kit.radius(c.chip_radius), kit.ink(c.row_hover_band));
        }
        crate::icons::paint(ui.painter(), egui::Rect::from_center_size(kbd.center(), egui::Vec2::splat(c.nav_action_glyph_size)), crate::icons::Icon::Close, kit.ink(if clear.hovered() { c.row_ink } else { c.quiet_ink }));
        if clear.has_focus() {
            focus_inset(ui, kit, kbd, kit.radius(c.chip_radius));
        }
        if clear.clicked() {
            search.clear();
            cleared = true;
        }
    }
    let holds_query = !search.is_empty();
    let x = rect.left() + c.nav_row_pad_x + c.nav_icon_size + c.nav_row_gap;
    let field_rect = egui::Rect::from_min_max(egui::pos2(x, rect.top()), egui::pos2(kbd.left() - kit.space(SpaceRole::Xs), rect.bottom()));
    let field = ui.put(
        field_rect,
        egui::TextEdit::singleline(search)
            .id(id)
            .event_filter(egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: holds_query, ..egui::EventFilter::default() })
            .frame(egui::Frame::NONE)
            .hint_text(kit.text(SEARCH, c.nav_font, c.quiet_ink))
            .font(kit.font(c.nav_font))
            .text_color(kit.ink(c.row_ink))
            .vertical_align(Align::Center)
            .desired_width(field_rect.width()),
    );
    field.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, SEARCH));
    if row.clicked() || cleared {
        field.request_focus();
    }
    if field.has_focus() {
        focus_inset(ui, kit, rect, radius);
    }
    (field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)), field.id)
}

fn campaigns(ui: &mut egui::Ui, kit: &Kit, app: &App, found: &[app_state::session::Role], header: Option<&HeaderShown>, reader: Option<&crate::io::Reader>, acts: &mut Vec<Act>) {
    let shown = app.campaigns().shown_role();
    let several = app.campaigns().roles().count() > 1;
    for (role, slot) in found.iter().filter_map(|role| app.campaigns().slot(*role).map(|slot| (*role, slot))) {
        let name = slot.path().and_then(|path| path.file_stem()).map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let folder = slot.path().and_then(|path| path.parent()).and_then(|parent| parent.file_name()).map(|name| name.to_string_lossy().into_owned());
        let label = match slot.state() {
            Campaign::Opening { .. } => format!("{name} · opening…"),
            Campaign::Failed { .. } => format!("{name} · couldn’t open"),
            Campaign::Open { recording, .. } => app.notes().value().of(&recording.id).and_then(|notes| notes.name.clone()).unwrap_or_else(|| name.clone()),
            Campaign::Empty => name.clone(),
        };
        let current = shown == Some(role);
        let recording = match slot.state() {
            Campaign::Open { recording, .. } => Some(recording.id.clone()),
            _ => slot.path().and_then(|path| app.library().entries().iter().find(|entry| entry.path == *path)).map(|entry| entry.id.clone()),
        };
        let chosen_flag = recording.as_ref().and_then(|recording| app.edits().flag(recording));
        let edit_row = slot.path().map(|path| crate::library_controls::Row {
            path: path.clone(),
            name: name.clone(),
            recording: recording.clone().filter(|recording| !recording.0.is_empty()),
            role: Some(role),
            failed: matches!(slot.state(), Campaign::Failed { .. }),
            opening: matches!(slot.state(), Campaign::Opening { .. }),
            open: matches!(slot.state(), Campaign::Open { .. }),
            shown: current,
            flagged: chosen_flag.is_some(),
        });
        if let Some(path) = slot.path()
            && crate::library_controls::renaming(ui.ctx(), path)
        {
            crate::library_controls::rename_field(ui, kit, acts);
            continue;
        }
        let shown_header = header.filter(|header| current && header.role == role);
        let flag = match chosen_flag {
            Some(_) => shown_header.and_then(|header| header.campaign_flag),
            None => shown_header.and_then(|header| header.flag.clone()).and_then(Result::ok),
        };
        let lead = flag.map_or(Lead::Icon(crate::icons::Icon::Flag), Lead::Flag);
        let spoken = if current { shown_campaign(&label) } else { show_campaign(&label) };
        let row = Two { lead, title: &label, spoken: Some(&spoken), detail: folder.as_deref(), current, dot: current && several, action: Some((crate::icons::Icon::Close, format!("Close {name}"))) };
        let (response, closed) = two_line_row(ui, kit, &row);
        if let Some(edit_row) = &edit_row {
            crate::library_controls::row_input(ui, &response, edit_row, app.edits().busy());
        }
        let response = match slot.path() {
            Some(path) => response.on_hover_text(path.display().to_string()),
            None => response,
        };
        if closed {
            acts.push(Act::app(AppEvent::Campaign(role, CampaignEvent::Close)));
        } else if response.clicked() {
            acts.push(Act::app(AppEvent::Show(role)));
        }
        if let Campaign::Open { recording, .. } = slot.state()
            && current
        {
            egui::Frame::new().inner_margin(Kit::margin(kit.c.nav_row_pad_x, kit.space(SpaceRole::Xs))).show(ui, |ui| {
                recording_details(ui, kit, &recording.notices, reader);
            });
        }
        if let Campaign::Failed { why, .. } = slot.state() {
            egui::Frame::new().inner_margin(Kit::margin(kit.c.nav_row_pad_x, kit.space(SpaceRole::Xs))).show(ui, |ui| {
                ui.add(egui::Label::new(kit.text(why, kit.c.nav_detail_font, kit.c.negative_ink)).wrap());
                ui.add_space(kit.c.popover_compact_pad);
                if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, TRY_AGAIN).clicked() {
                    acts.push(Act::app(AppEvent::Campaign(role, CampaignEvent::Retry)));
                }
            });
        }
    }
}

fn library(ui: &mut egui::Ui, kit: &Kit, app: &App, search: &str, found: &app_state::library::Found, acts: &mut Vec<Act>) -> bool {
    let c = &kit.c;
    let library = app.library();
    let (entries, problem, folder) = match library.state() {
        Listing::NoFolder => (&[][..], Some(NO_LIBRARY.to_owned()), None),
        Listing::Reading { entries, folder, .. } if entries.is_empty() => (&[][..], Some(SCANNING.to_owned()), Some(folder)),
        Listing::Reading { entries, folder, .. } | Listing::Listed { entries, folder } => (entries.as_slice(), None, Some(folder)),
        Listing::Failed { entries, why, folder } => (entries.as_slice(), Some(why.clone()), Some(folder)),
    };
    let open = app.settings().value().sidebar.library_open;
    if !found.searching {
        let unopened = entries.iter().filter(|entry| app.campaigns().holding(&entry.path).is_none()).count();
        let heading = if unopened == 0 { LIBRARY.to_owned() } else { format!("{LIBRARY} {unopened}") };
        if nav_group(ui, kit, &heading, Some(open), None).toggled {
            acts.push(changed_settings(app, |settings| settings.sidebar.library_open = !open));
        }
        if !open {
            return false;
        }
    }
    let labels = entry_labels(entries, folder.map(std::path::PathBuf::as_path));
    let matching: Vec<_> = found.library.iter().filter_map(|at| entries.get(*at).zip(labels.get(*at))).collect();
    let quiet = |ui: &mut egui::Ui, text: String| {
        egui::Frame::new().inner_margin(Kit::margin(c.nav_row_pad_x, kit.space(SpaceRole::Xs))).show(ui, |ui| ui.label(kit.text(text, c.nav_detail_font, c.quiet_ink)));
    };
    let troubled = problem.is_some();
    if let Some(problem) = problem {
        quiet(ui, problem);
        egui::Frame::new().inner_margin(Kit::margin(c.nav_row_pad_x, kit.space(SpaceRole::Xs))).show(ui, |ui| match library.state() {
            Listing::Failed { .. } if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, TRY_AGAIN).clicked() => acts.push(Act::app(AppEvent::Library(LibraryEvent::Retry))),
            Listing::NoFolder if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, CHOOSE_LIBRARY).clicked() => acts.push(Act::PickFolder(crate::settings_page::Folder::Recordings)),
            _ => {}
        });
    }
    if !troubled {
        if entries.is_empty() && library.unread().is_empty() {
            quiet(ui, EMPTY_FOLDER.to_owned());
        } else if found.searching && found.open.is_empty() && matching.is_empty() {
            quiet(ui, no_match(search.trim()));
        }
    }
    let unread = library.unread();
    for entry in unread {
        let name = entry.path.file_name().map_or_else(|| entry.name.clone(), |name| name.to_string_lossy().into_owned());
        let line = egui::Frame::new().inner_margin(Kit::margin(c.nav_row_pad_x, kit.space(SpaceRole::Xs))).show(ui, |ui| ui.label(kit.text(unreadable(&name, entry.unread.as_deref().unwrap_or_default()), c.nav_detail_font, c.quiet_ink)));
        line.inner.on_hover_text(entry.path.display().to_string());
    }
    if !unread.is_empty() {
        egui::Frame::new().inner_margin(Kit::margin(c.nav_row_pad_x, kit.space(SpaceRole::Xs))).show(ui, |ui| {
            if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, READ_AGAIN).clicked() {
                acts.push(Act::app(AppEvent::Library(LibraryEvent::Refresh)));
            }
        });
    }
    egui::ScrollArea::vertical().id_salt("library").auto_shrink([false, true]).show_rows(ui, c.campaign_row_height, matching.len(), |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (entry, label) in &matching[range] {
            let folder = entry.path.parent().and_then(|parent| parent.file_name()).map(|name| name.to_string_lossy().into_owned());
            if crate::library_controls::renaming(ui.ctx(), &entry.path) {
                crate::library_controls::rename_field(ui, kit, acts);
                continue;
            }
            let row = Two { lead: Lead::Icon(crate::icons::Icon::File), title: label, spoken: None, detail: folder.as_deref(), current: false, dot: false, action: None };
            let (response, _) = two_line_row(ui, kit, &row);
            let edit_row = crate::library_controls::Row {
                path: entry.path.clone(),
                name: entry.path.file_stem().map_or_else(|| entry.name.clone(), |stem| stem.to_string_lossy().into_owned()),
                recording: Some(entry.id.clone()).filter(|recording| !recording.0.is_empty()),
                role: None,
                failed: false,
                opening: false,
                open: false,
                shown: false,
                flagged: false,
            };
            crate::library_controls::row_input(ui, &response, &edit_row, app.edits().busy());
            if response.on_hover_text(entry.path.display().to_string()).clicked() {
                acts.push(Act::app(AppEvent::Open(entry.path.clone())));
            }
        }
    });
    found.more && egui::Frame::new().inner_margin(Kit::margin(c.nav_row_pad_x, kit.space(SpaceRole::Xs))).show(ui, |ui| kit_ui::button(ui, kit, Kind::Quiet, Size::Small, SHOW_MORE).clicked()).inner
}

pub fn shown_campaign(name: &str) -> String {
    format!("{name}, shown campaign")
}

pub fn show_campaign(name: &str) -> String {
    format!("Show {name}")
}

pub fn entry_labels(entries: &[app_state::library::Entry], root: Option<&std::path::Path>) -> Vec<String> {
    let lowered: Vec<String> = entries.iter().map(|entry| entry.name.to_lowercase()).collect();
    let mut names: HashMap<&str, usize> = HashMap::with_capacity(entries.len());
    for name in &lowered {
        *names.entry(name.as_str()).or_default() += 1;
    }
    entries
        .iter()
        .zip(&lowered)
        .map(|(entry, lowered)| {
            let twins = names.get(lowered.as_str()).copied().unwrap_or_default();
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

fn header(ui: &mut egui::Ui, kit: &Kit, shown: &Shown<'_>, slider_min_width: f32, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let app = shown.app;
    let full = ui.max_rect();
    let bar = egui::Rect::from_min_size(full.min, egui::vec2(full.width(), c.header_bar_height)).shrink2(egui::vec2(c.header_pad_x, 0.0));
    if let Location::Settings(section) = app.location() {
        breadcrumb(ui, kit, bar, section);
        return;
    }
    let medium = full.width() <= c.header_medium_below;
    let narrow = full.width() <= c.header_narrow_below;
    let placed = |ui: &mut egui::Ui, key: &str, rect: egui::Rect, add: &mut dyn FnMut(&mut egui::Ui)| -> f32 {
        let used = ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)).id_salt(key), |ui| {
            ui.spacing_mut().item_spacing.x = c.header_gap;
            add(ui);
            ui.min_rect().width()
        });
        used.inner
    };
    let remembered = |ui: &egui::Ui, key: &str| ui.data(|data| data.get_temp::<f32>(egui::Id::new(("header width", key)))).unwrap_or(0.0);
    let remember = |ui: &egui::Ui, key: &str, width: f32, was: f32| {
        if (width - was).abs() >= c.control_stroke {
            ui.data_mut(|data| data.insert_temp(egui::Id::new(("header width", key)), width));
            ui.ctx().request_repaint();
        }
    };
    let tools_was = remembered(ui, "tools");
    let tools_rect = egui::Rect::from_min_max(egui::pos2((bar.right() - tools_was).max(bar.left()), bar.top()), bar.max);
    let analytics = app.location() == Location::Analytics && app.campaigns().shown().is_some();
    let tools = placed(ui, "header tools", tools_rect, &mut |ui| {
        if analytics {
            crate::arrange::toolbar(ui, kit, app, medium, narrow, acts);
            if crate::arrange::editing(app).is_none() && !narrow && kit_ui::button(ui, kit, Kind::Secondary, Size::Regular, crate::export::dialog::EXPORT_PAGE).clicked() {
                acts.push(Act::App(Box::new(AppEvent::ExportOf(app_state::export::Target::Page(app.pages().shown().clone())))));
            }
        }
        if app.location() == Location::Map && app.campaigns().shown().is_some() {
            crate::map_gear::gear(ui, kit, app, &shown.map_inputs, acts);
        }
        let controlled = matches!(app.map_place(), Some(app_state::map::MapSurface::Page | app_state::map::MapSurface::PopOut));
        if app.location() == Location::Map && controlled && shown.map.is_some() {
            crate::map_controls::popout(ui, kit, app, acts);
        }
        if app.location() == Location::Map
            && controlled
            && let Some(app_state::map::MapView::Ready { camera, .. }) = shown.map
        {
            if !narrow && kit_ui::button(ui, kit, Kind::Secondary, Size::Regular, crate::export::dialog::EXPORT_MAP).clicked() {
                acts.push(Act::App(Box::new(AppEvent::ExportOf(app_state::export::Target::Map))));
            }
            crate::map_controls::camera(ui, kit, camera, acts);
            if camera.mode == app_state::map::CameraMode::Fly
                && let Some(aircraft) = &shown.aircraft
            {
                crate::details::aircraft::trigger(ui, kit, camera, aircraft, acts);
            }
        }
    });
    remember(ui, "tools", tools, tools_was);
    let tools_left = bar.right() - tools;
    let has_flag = shown.header.is_some_and(|header| header.flag.is_some() || header.chosen.is_some() || header.player.is_some());
    let flag_clear = if !has_flag {
        0.0
    } else if narrow {
        c.header_flag_compact_width + c.header_gap + c.header_gap
    } else {
        c.header_flag_width + c.header_gap
    };
    let play_was = remembered(ui, "playback");
    let play_x = egui::Align2::CENTER_CENTER
        .anchor_size(full.center(), egui::vec2(play_was, c.header_bar_height))
        .left()
        .min(tools_left - c.header_gap - play_was)
        .max(bar.left() + flag_clear);
    let play_right = (tools_left - c.header_gap).max(play_x);
    let play_rect = egui::Rect::from_min_max(egui::pos2(play_x, bar.top()), egui::pos2(play_right, bar.bottom()));
    let played = placed(ui, "header playback", play_rect, &mut |ui| {
        ui.set_clip_rect(play_rect.intersect(ui.clip_rect()));
        transport(ui, kit, shown, medium, narrow, acts);
    });
    remember(ui, "playback", played, play_was);
    if let Some(header) = shown.header {
        let country = egui::Rect::from_min_max(egui::pos2(bar.left() - c.header_trigger_pad_left, bar.top()), egui::pos2((play_x - c.header_gap).max(bar.left()), full.bottom()));
        placed(ui, "header country", country, &mut |ui| {
            ui.set_clip_rect(country);
            header_country(ui, kit, header, shown.country_flags, full.width(), acts);
        });
    }
    let line_left = (bar.left() + flag_clear).min(bar.right());
    let line = egui::Rect::from_min_max(egui::pos2(line_left, full.bottom() - c.header_timeline_height), egui::pos2(bar.right(), full.bottom()));
    let marks = app.campaigns().shown().map(|(_, branch)| marks(branch)).unwrap_or_default();
    let timeline_state = TimelineState {
        sample: app.sample(),
        extent: app.playback().extent(),
        marks: &marks,
        prepared: shown.prepared,
        min_width: slider_min_width,
    };
    placed(ui, "header timeline", line, &mut |ui| timeline(ui, kit, &timeline_state, acts));
}

fn breadcrumb(ui: &mut egui::Ui, kit: &Kit, bar: egui::Rect, section: app_state::app::Section) {
    let c = &kit.c;
    let current = crate::settings_page::SECTIONS.iter().find(|(at, _)| *at == section).map_or("", |(_, label)| *label);
    let first = label_galley(ui, kit, SETTINGS, c.nav_font, kit.ink(c.quiet_ink), false, bar.width());
    let mut x = bar.left();
    let y = bar.center().y;
    let first_width = first.size().x;
    ui.painter().galley(from_left(x, y, first.size()).min, first, kit.ink(c.quiet_ink));
    x += first_width + kit.space(SpaceRole::Xs);
    crate::icons::paint(ui.painter(), from_left(x, y, egui::Vec2::splat(c.nav_chevron_size)), crate::icons::Icon::ChevronRight, kit.ink(c.quiet_ink));
    x += c.nav_chevron_size + kit.space(SpaceRole::Xs);
    let last = label_galley(ui, kit, current, c.nav_font, kit.ink(c.row_ink), true, bar.right() - x);
    let rect = from_left(x, y, last.size());
    ui.painter().galley(rect.min, last, kit.ink(c.row_ink));
    ui.interact(rect, egui::Id::new("breadcrumb"), egui::Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, format!("{SETTINGS} › {current}")));
}

struct PlaybackState<'a> {
    sample: Option<playback_clock::Sample>,
    extent: Option<playback_clock::Extent>,
    speed: Speed,
    gaps: &'a [(i32, i32)],
    medium: bool,
    narrow: bool,
}

struct TimelineState<'a> {
    sample: Option<playback_clock::Sample>,
    extent: Option<playback_clock::Extent>,
    marks: &'a [(i32, i32, String, bool)],
    prepared: Option<f32>,
    min_width: f32,
}

fn transport(ui: &mut egui::Ui, kit: &Kit, shown: &Shown<'_>, medium: bool, narrow: bool, acts: &mut Vec<Act>) {
    let app = shown.app;
    let gaps: Vec<(i32, i32)> = app.campaigns().shown().map(|(_, branch)| branch.gaps.iter().map(|g| (g.first, g.last)).collect()).unwrap_or_default();
    let state = PlaybackState {
        sample: app.sample(),
        extent: app.playback().extent(),
        speed: app.playback().speed(),
        gaps: &gaps,
        medium,
        narrow,
    };
    let mut chosen = Vec::new();
    playback(ui, kit, &state, &mut |ui| {
        history(ui, kit, app, &mut chosen);
        mute(ui, kit, app, &mut chosen);
    }, acts);
    acts.extend(chosen);
}

pub const MUTE: &str = "Mute map audio";
pub const UNMUTE: &str = "Unmute map audio";
pub const MUTE_FAILED: &str = "Couldn’t change map audio";

fn mute(ui: &mut egui::Ui, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let settings = app.settings().value();
    let muted = settings.map.muted;
    let label = if muted { UNMUTE } else { MUTE };
    let failed = app.settings().status() == app_state::document::WriteStatus::Failed && app.settings().disk().map.muted != muted;
    let tip = if failed { format!("{label} · {MUTE_FAILED}") } else { label.to_owned() };
    let response = crate::icons::button(ui, kit, if muted { crate::icons::Icon::VolumeOff } else { crate::icons::Icon::Volume }, c.icon_button_size, c.toolbar_icon_size, label, true);
    if kit_ui::on_hover_tooltip(response, kit, &tip, true).clicked() {
        let mut next = settings.clone();
        next.map.muted = !muted;
        acts.push(Act::app(AppEvent::Settings(next)));
    }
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

fn step_button(ui: &mut egui::Ui, kit: &Kit, icon: crate::icons::Icon, name: &str, enabled: bool) -> egui::Response {
    let c = &kit.c;
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(c.button_height), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let response = if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, name));
    let radius = kit.radius(c.chip_radius);
    let fill = if !enabled {
        egui::Color32::TRANSPARENT
    } else if response.is_pointer_button_down_on() {
        kit.ink(c.button_press_band)
    } else if response.hovered() || response.has_focus() {
        kit.ink(c.button_hover_band)
    } else {
        egui::Color32::TRANSPARENT
    };
    let painter = ui.painter();
    if fill != egui::Color32::TRANSPARENT {
        painter.rect_filled(rect, radius, fill);
    }
    if enabled && response.has_focus() {
        painter.rect_stroke(rect, radius, egui::Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), egui::StrokeKind::Outside);
    }
    let ink = if !enabled {
        kit.faded(c.quiet_ink, c.disabled_opacity)
    } else if response.hovered() || response.has_focus() {
        kit.ink(c.button_ink)
    } else {
        kit.ink(c.quiet_ink)
    };
    let glyph = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(c.toolbar_icon_size));
    crate::icons::paint(painter, glyph, icon, ink);
    kit_ui::on_hover_tooltip(response, kit, name, false)
}

fn play_button(ui: &mut egui::Ui, kit: &Kit, playing: bool, enabled: bool) -> egui::Response {
    let c = &kit.c;
    let name = if playing { PAUSE } else { PLAY };
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(c.button_height), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let response = if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, name));
    let scale = if enabled && response.is_pointer_button_down_on() { c.play_press_scale_ratio } else { 1.0 };
    let diameter = c.button_height * scale;
    let circle = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(diameter));
    let radius = f32::midpoint(diameter, 0.0);
    let round = kit.radius(c.round_radius);
    let painter = ui.painter();
    if enabled {
        if playing {
            painter.circle_filled(rect.center(), radius + c.play_ring_width, kit.ink(c.placeholder_band));
        } else {
            let glow = egui::Shadow {
                offset: [0, c.play_glow_offset_y.round().clamp(f32::from(i8::MIN), f32::from(i8::MAX)) as i8],
                blur: c.play_glow_blur.round().clamp(0.0, f32::from(u8::MAX)) as u8,
                spread: 0,
                color: kit.faded(c.primary_band, c.play_glow_opacity),
            };
            painter.add(glow.as_shape(circle, round));
        }
    }
    let fill = if enabled { kit.ink(c.primary_band) } else { kit.faded(c.primary_band, c.disabled_opacity) };
    painter.circle_filled(rect.center(), radius, fill);
    if enabled && (response.hovered() || response.has_focus()) {
        painter.circle_filled(rect.center(), radius, kit.ink(c.button_hover_band));
    }
    if enabled && response.has_focus() {
        painter.circle_stroke(rect.center(), radius + c.focus_stroke, egui::Stroke::new(c.focus_stroke, kit.ink(c.focus_line)));
    }
    let glyph_ink = if enabled { kit.ink(c.primary_ink) } else { kit.faded(c.primary_ink, c.disabled_opacity) };
    let nudge = if playing { 0.0 } else { c.control_stroke };
    let glyph_center = egui::pos2(rect.center().x + nudge, rect.center().y);
    let glyph = egui::Rect::from_center_size(glyph_center, egui::Vec2::splat(c.toolbar_icon_size * scale));
    let icon = if playing { crate::icons::Icon::Pause } else { crate::icons::Icon::Play };
    crate::icons::paint(painter, glyph, icon, glyph_ink);
    kit_ui::on_hover_tooltip(response, kit, name, false)
}

pub const RECORDING_GAPS: &str = "Recording gaps";
pub const PLAYBACK: &str = "Playback";
pub const PLAYBACK_CONTROLS: &str = "Playback controls";
pub const PLAYBACK_HELP: &str = "Dates are in the shown campaign’s game calendar. A date picked in the calendar is a draft until Go to date, or Enter on a day. Only views following playback move with these controls.";

fn named_group(ui: &egui::Ui, label: &str, description: Option<&str>) {
    ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
        node.set_role(egui::accesskit::Role::Group);
        node.set_label(label);
        if let Some(description) = description {
            node.set_description(description);
        }
    });
}

fn playback(ui: &mut egui::Ui, kit: &Kit, state: &PlaybackState<'_>, history: &mut dyn FnMut(&mut egui::Ui), acts: &mut Vec<Act>) {
    let c = &kit.c;
    ui.horizontal_centered(|ui| {
        named_group(ui, PLAYBACK, Some(PLAYBACK_HELP));
        ui.spacing_mut().item_spacing.x = c.header_gap;
        let (first, last) = state.extent.map_or((0, 0), |extent| (extent.first, extent.last));
        let hour = state.sample.map_or(first, |sample| sample.hour());
        let playing = state.sample.is_some_and(|sample| sample.playing);
        let open = state.sample.is_some();
        if state.medium {
            let bounds = state.extent.map(|ext| crate::components::calendar::CalendarBounds::from_extent(ext, state.gaps));
            let out = crate::components::calendar::date_time_picker(
                ui,
                kit,
                crate::components::calendar::DatePickerConfig {
                    id: egui::Id::new("header date picker"),
                    label: "Date",
                    hide_label: true,
                    value: state.sample.map(|sample| sample.hour()),
                    other_value: None,
                    bounds: bounds.as_ref(),
                    commit_label: "Go to date",
                    require_armed: true,
                    muted_icon: true,
                    width: c.header_date_medium_width,
                    align: kit_ui::PopoverAlign::Start,
                },
                None,
            );
            if let Some(target) = out.committed {
                acts.push(Act::app(AppEvent::Playback(PlaybackEvent::Seek(target))));
            }
        } else {
            crate::components::calendar::header_date_picker(ui, kit, state.sample, state.extent, state.gaps, acts);
        }
        ui.horizontal_centered(|ui| {
            named_group(ui, PLAYBACK_CONTROLS, None);
            ui.spacing_mut().item_spacing.x = if state.narrow { c.menu_item_gap } else { c.toolbar_gap };
            if step_button(ui, kit, crate::icons::Icon::ChevronsLeft, PREVIOUS_HOUR, open && hour > first).clicked() {
                acts.push(Act::app(AppEvent::Playback(PlaybackEvent::Step(Step::HourBack))));
            }
            if play_button(ui, kit, playing, open && (playing || hour < last)).clicked() {
                acts.push(Act::app(AppEvent::Playback(PlaybackEvent::Toggle)));
            }
            if step_button(ui, kit, crate::icons::Icon::ChevronsRight, NEXT_HOUR, open && hour < last).clicked() {
                acts.push(Act::app(AppEvent::Playback(PlaybackEvent::Step(Step::HourOn))));
            }
        });
        crate::popovers::speed_menu(ui, kit, state.speed, open, state.narrow, acts);
        history(ui);
    });
}


fn timeline_hover_readout(ctx: &egui::Context, kit: &Kit, id: egui::Id, text: &str, at: egui::Pos2, flipped: bool) {
    let c = &kit.c;
    let viewport = ctx.content_rect();
    let plate = kit_ui::overlay_plate(kit, kit_ui::SurfaceLevel::Overlay)
        .corner_radius(kit.radius(c.chip_radius))
        .inner_margin(Kit::margin(c.text_tooltip_pad_x, c.text_tooltip_compact_pad_y));
    let (pivot, x) = if flipped {
        (egui::Align2::RIGHT_CENTER, (at.x - c.timeline_hover_offset).max(viewport.left() + c.text_tooltip_edge))
    } else {
        (egui::Align2::LEFT_CENTER, (at.x + c.timeline_hover_offset).min(viewport.right() - c.text_tooltip_edge))
    };
    let y = at.y.clamp(viewport.top() + c.text_tooltip_edge, viewport.bottom() - c.text_tooltip_edge);
    egui::Area::new(id)
        .order(egui::Order::Tooltip)
        .pivot(pivot)
        .fixed_pos(egui::pos2(x, y))
        .constrain(true)
        .interactable(false)
        .show(ctx, |ui| {
            kit_ui::overlay(ui, kit, plate, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                ui.label(kit.text(text, c.timeline_hover_font, c.overlay_ink));
            });
        });
}

fn timeline(ui: &mut egui::Ui, kit: &Kit, state: &TimelineState<'_>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let (first, last) = state.extent.map_or((0, 0), |extent| (extent.first, extent.last));
    let span = f64::from(last - first);
    let enabled = state.sample.is_some() && span > 0.0;
    let position = state.sample.map_or(f64::from(first), |sample| sample.position).clamp(f64::from(first), f64::from(last));
    let width = ui.available_width().max(state.min_width);
    let height = ui.available_height().max(c.timeline_knob_size);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), if enabled { egui::Sense::drag() } else { egui::Sense::hover() });
    let response = if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response };
    let knob_size = c.timeline_knob_size;
    let knob_inset = f32::midpoint(knob_size, 0.0).min(f32::midpoint(rect.width(), 0.0));
    let travel_left = rect.left() + knob_inset;
    let travel_right = (rect.right() - knob_inset).max(travel_left);
    let travel = (travel_right - travel_left).max(1.0);
    let x_of = |hour: f64| -> f32 {
        if span <= 0.0 {
            travel_left
        } else {
            travel_left + ((hour - f64::from(first)) / span).clamp(0.0, 1.0) as f32 * travel
        }
    };
    let hour_at = |x: f32| -> f64 {
        let frac = f64::from(((x - travel_left) / travel).clamp(0.0, 1.0));
        (f64::from(first) + frac * span).clamp(f64::from(first), f64::from(last))
    };
    let valuetext = crate::kept::slider_text(state.sample.map(|sample| sample.hour()), state.marks);
    response.widget_info(|| egui::WidgetInfo::slider(enabled, position, TIMELINE));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(egui::accesskit::Role::Slider);
        node.set_label(TIMELINE);
        node.set_value(valuetext.as_str());
        if enabled {
            node.add_action(egui::accesskit::Action::Focus);
            node.add_action(egui::accesskit::Action::Increment);
            node.add_action(egui::accesskit::Action::Decrement);
        }
    });
    let interact_pos = ui.input(|input| input.pointer.interact_pos());
    if enabled {
        if response.drag_started() {
            response.request_focus();
            let target = interact_pos.map_or(position, |at| hour_at(at.x));
            acts.push(Act::app(AppEvent::Playback(PlaybackEvent::ScrubBegin(target))));
        }
        if response.drag_stopped() {
            let target = interact_pos.map_or(position, |at| hour_at(at.x));
            acts.push(Act::app(AppEvent::Playback(PlaybackEvent::ScrubMove(target))));
            acts.push(Act::app(AppEvent::Playback(PlaybackEvent::ScrubEnd)));
        } else if response.dragged()
            && let Some(at) = interact_pos
        {
            let target = hour_at(at.x);
            if (target - position).abs() > 0.0 {
                acts.push(Act::app(AppEvent::Playback(PlaybackEvent::ScrubMove(target))));
            }
        }
        if let Some(by) = crate::access::stepped(ui, response.id) {
            let step = if by > 0 { Step::HourOn } else { Step::HourBack };
            acts.push(Act::app(AppEvent::Playback(PlaybackEvent::Step(step))));
        }
        if response.has_focus() {
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() });
            });
            let keys: Vec<egui::Key> = ui.input(|input| {
                input
                    .events
                    .iter()
                    .filter_map(|event| match event {
                        egui::Event::Key { key, pressed: true, .. } => Some(*key),
                        _ => None,
                    })
                    .collect()
            });
            for key in keys {
                match key {
                    egui::Key::ArrowLeft | egui::Key::ArrowDown => acts.push(Act::app(AppEvent::Playback(PlaybackEvent::Step(Step::HourBack)))),
                    egui::Key::ArrowRight | egui::Key::ArrowUp => acts.push(Act::app(AppEvent::Playback(PlaybackEvent::Step(Step::HourOn)))),
                    egui::Key::PageDown => acts.push(Act::app(AppEvent::Playback(PlaybackEvent::Step(Step::DayBack)))),
                    egui::Key::PageUp => acts.push(Act::app(AppEvent::Playback(PlaybackEvent::Step(Step::DayOn)))),
                    egui::Key::Home => acts.push(Act::app(AppEvent::Playback(PlaybackEvent::Seek(first)))),
                    egui::Key::End => acts.push(Act::app(AppEvent::Playback(PlaybackEvent::Seek(last)))),
                    _ => {}
                }
            }
        }
    }
    let center_y = rect.center().y;
    let track_half = f32::midpoint(c.timeline_track_height, 0.0);
    let track = egui::Rect::from_min_max(egui::pos2(rect.left(), center_y - track_half), egui::pos2(rect.right(), center_y + track_half));
    let round = kit.radius(c.round_radius);
    ui.painter().rect_filled(track, round, kit.faded(c.timeline_track_band, c.timeline_track_opacity));
    let travel_of = crate::kept::Travel { left: travel_left, length: travel, first, last };
    let now = crate::kept::Now::of(state.sample);
    let fill = crate::kept::FillPiece { node: response.id, travel: travel_of.clone(), enabled, track, round, ink: kit.ink(c.primary_band), marks: state.marks.into() };
    crate::kept::piece(ui, crate::kept::Piece::Fill(fill), now);
    if enabled
        && let Some(frac) = state.prepared.filter(|&frac| frac > 0.0 && frac < 1.0)
    {
        let top = center_y + c.timeline_prepared_offset;
        let strip = egui::Rect::from_min_max(egui::pos2(travel_left, top), egui::pos2(travel_left + travel * frac, top + c.timeline_prepared_height));
        ui.painter().rect_filled(strip, round, kit.faded(c.primary_band, c.timeline_prepared_opacity));
    }
    let mark_half_h = f32::midpoint(c.timeline_gap_height, 0.0);
    let mark_radius = egui::CornerRadius::same(c.timeline_gap_radius.round().clamp(0.0, f32::from(u8::MAX)) as u8);
    let halo_color = chrome_fill(kit).gamma_multiply(c.timeline_gap_halo_opacity);
    let halo_radius = egui::CornerRadius::same((c.timeline_gap_radius + c.timeline_gap_halo).round().clamp(0.0, f32::from(u8::MAX)) as u8);
    let half_hour = f64::from(f32::midpoint(1.0, 0.0));
    let mut hovering_mark = false;
    let gaps = ui.new_child(egui::UiBuilder::new().id_salt("recording gaps").max_rect(rect));
    if state.marks.iter().any(|(.., gap)| *gap) {
        ui.ctx().accesskit_node_builder(gaps.unique_id(), |node| {
            node.set_role(egui::accesskit::Role::List);
            node.set_label(RECORDING_GAPS);
        });
    }
    for (at_index, (from, to, text, gap)) in state.marks.iter().enumerate() {
        let gap = *gap;
        let (start, end) = if gap {
            ((f64::from(*from) - half_hour).max(f64::from(first)), (f64::from(*to) + half_hour).min(f64::from(last)))
        } else {
            (f64::from(*from), f64::from(*to))
        };
        let mut left = x_of(start);
        let mut right = x_of(end).max(left + c.timeline_mark_min_width);
        if right > travel_right {
            right = travel_right;
            left = (right - c.timeline_mark_min_width).max(travel_left);
        }
        let area = egui::Rect::from_x_y_ranges(left..=right, (center_y - mark_half_h)..=(center_y + mark_half_h));
        if gap {
            ui.painter().rect_filled(area.expand(c.timeline_gap_halo), halo_radius, halo_color);
            ui.painter().rect_filled(area, mark_radius, kit.ink(c.warning_mark));
        } else {
            ui.painter().rect_filled(area, mark_radius, kit.ink(c.quiet_ink));
        }
        let owner = if gap { &gaps } else { &*ui };
        let mark = owner.interact(area, ui.id().with(("timeline mark", at_index, from, to)), egui::Sense::hover());
        mark.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, text.as_str()));
        if gap {
            ui.ctx().accesskit_node_builder(mark.id, |node| node.set_role(egui::accesskit::Role::ListItem));
        }
        if mark.hovered() && !response.dragged() {
            hovering_mark = true;
        }
        if !response.dragged() {
            kit_ui::on_hover_tooltip(mark, kit, text.as_str(), false);
        }
    }
    if enabled {
        let active = response.hovered() || response.dragged() || response.has_focus();
        let duration = if kit.reduced { 0.0 } else { kit.tokens.motion.hover.seconds() };
        let t = ui.ctx().animate_bool_with_time(response.id.with("knob scale"), active, duration);
        let scale = c.timeline_knob_rest_scale_ratio + (c.timeline_knob_active_scale_ratio - c.timeline_knob_rest_scale_ratio) * t;
        let diameter = c.timeline_knob_size * scale;
        let shadow_rgb = kit.tokens.elevation.overlay[0].colour.srgb;
        let shadow_color = egui::Color32::from_rgba_unmultiplied(
            shadow_rgb.r,
            shadow_rgb.g,
            shadow_rgb.b,
            scene_style::pack_alpha(c.timeline_knob_shadow_opacity),
        );
        let (shadow_y, shadow_blur) = if response.has_focus() {
            (c.timeline_knob_focus_shadow_offset_y, c.timeline_knob_focus_shadow_blur)
        } else {
            (c.timeline_knob_shadow_offset_y, c.timeline_knob_shadow_blur)
        };
        let shadow = egui::Shadow {
            offset: [0, shadow_y.round().clamp(f32::from(i8::MIN), f32::from(i8::MAX)) as i8],
            blur: shadow_blur.round().clamp(0.0, f32::from(u8::MAX)) as u8,
            spread: 0,
            color: shadow_color,
        };
        let ring = response.has_focus().then(|| (c.timeline_focus_ring, kit.faded(c.focus_line, c.edit_line_opacity)));
        let knob = crate::kept::KnobPiece { travel: travel_of, center_y, diameter, round, ink: kit.ink(c.primary_ink), ring, shadow };
        crate::kept::piece(ui, crate::kept::Piece::Knob(knob), now);
    }
    let hover_pos = if response.dragged() {
        interact_pos
    } else if response.hovered() && !hovering_mark {
        ui.input(|input| input.pointer.hover_pos())
    } else {
        None
    };
    if enabled
        && let Some(pointer) = hover_pos
    {
        let hover_hour = hour_at(pointer.x).round() as i32;
        let in_gap = state.marks.iter().any(|(from, to, _, gap)| *gap && (*from..=*to).contains(&hover_hour));
        let text = if in_gap {
            format!("{} · {RECORDING_GAP}", widget_core::date::format_date_time(hover_hour))
        } else {
            widget_core::date::format_date_time(hover_hour)
        };
        let flipped = pointer.x > rect.right() - c.timeline_hover_flip;
        let anchor_x = pointer.x.clamp(travel_left, travel_right);
        timeline_hover_readout(ui.ctx(), kit, response.id.with("hover readout"), &text, egui::pos2(anchor_x, center_y), flipped);
    }
}

pub fn detail_groups(notices: &[Notice]) -> Vec<(&'static str, Vec<String>)> {
    let mut groups: Vec<(&'static str, Vec<String>)> = Vec::new();
    for notice in notices {
        let (title, line) = match notice {
            Notice::UnrecognisedBuild { version } => (GAME_VERSION_UNVERIFIED, version.clone()),
            Notice::Damaged { parts, detail } => (RECORDING_DAMAGE, format!("{parts} · {detail}")),
            Notice::Partial { detail } => (PARTIAL_RECORDING, detail.clone()),
            Notice::MapOnly { omits } => (MAP_AND_BATTLES_ONLY, omits.clone()),
            Notice::Mods { detail } => (MODS, detail.clone()),
            Notice::ArtMissing { detail } => (ART, detail.clone()),
            Notice::EventLoss { .. } => continue,
        };
        match groups.iter_mut().find(|(held, _)| *held == title) {
            Some((_, lines)) if lines.contains(&line) => {}
            Some((_, lines)) => lines.push(line),
            None => groups.push((title, vec![line])),
        }
    }
    groups
}

pub fn unheld_title(group: &unheld::Group) -> String {
    let values = group.data.len();
    let only = group.data.first().filter(|_| values == 1).map(|(data, _)| data.as_str());
    let title = match &group.cause {
        Some(unheld::Cause::Mod { name }) => match only {
            Some(data) => format!("{name} changes how {data} is stored"),
            None => format!("{name} changes how {values} values are stored"),
        },
        Some(unheld::Cause::Dlc { name }) => format!("Requires {name}"),
        Some(unheld::Cause::GameBuild { version }) => format!("{GAME_VERSION_UNVERIFIED} · {version}"),
        Some(unheld::Cause::Damage) => RECORDING_DAMAGE.to_owned(),
        Some(unheld::Cause::CaptureMode) => MAP_AND_BATTLES_ONLY.to_owned(),
        Some(unheld::Cause::OlderFormat | unheld::Cause::FormatChanged) => OLDER_RECORDING.to_owned(),
        None => group.reason.trim_end_matches('.').to_owned(),
    };
    format!("{title} · {values} {}", if values == 1 { "value" } else { "values" })
}

pub fn shown_names(names: &[String], limit: usize) -> Vec<String> {
    let mut shown: Vec<String> = names.iter().take(limit).cloned().collect();
    if names.len() > limit {
        shown.push(format!("+{}", names.len() - limit));
    }
    shown
}

pub fn recorded_with_lines(with: &crate::io::RecordedWith, limit: usize) -> Vec<String> {
    let mut lines = vec![format!("Game {}", with.game_version), format!("Format {}", with.format)];
    if !with.mods.is_empty() {
        lines.push(format!("{MODS} · {}", shown_names(&with.mods, limit).join(", ")));
    }
    if !with.dlc.is_empty() {
        lines.push(format!("{} DLC", with.dlc.len()));
    }
    lines
}

pub fn details_label(count: usize) -> String {
    if count == 0 { RECORDING_DETAILS.to_owned() } else { format!("{RECORDING_DETAILS} · {count}") }
}

fn recording_details(ui: &mut egui::Ui, kit: &Kit, notices: &[Notice], reader: Option<&crate::io::Reader>) {
    let groups = detail_groups(notices);
    let limit = kit.c.recording_details_names_count as usize;
    let count = groups.iter().map(|(_, lines)| lines.len()).sum::<usize>() + reader.map_or(0, |reader| reader.unheld.len());
    let label = details_label(count);
    let heading = |ui: &mut egui::Ui, text: String| {
        ui.label(kit.text(text, TypeRole::BodyStrong, kit.c.row_ink));
    };
    let line = |ui: &mut egui::Ui, text: &str| {
        ui.add(egui::Label::new(kit.text(text, TypeRole::Body, kit.c.quiet_ink)).wrap());
    };
    let response = ui.menu_button(kit.text(label.as_str(), kit.c.button_font, kit.c.button_ink), |ui| {
        ui.set_max_width(kit.c.notice_max_width);
        for (title, lines) in &groups {
            heading(ui, format!("{title} · {}", lines.len()));
            for text in lines {
                line(ui, text);
            }
        }
        let unheld = reader.map(|reader| reader.unheld.groups()).unwrap_or_default();
        if !unheld.is_empty() {
            heading(ui, format!("{} · {}", crate::missing::DATA_MISSING, unheld.len()));
            for group in &unheld {
                line(ui, &unheld_title(group));
                let names: Vec<String> = group.data.iter().map(|(data, hour)| match hour {
                    Some(hour) => format!("{data} · {}", widget_core::date::format_date_time(*hour)),
                    None => data.clone(),
                }).collect();
                for name in shown_names(&names, limit) {
                    line(ui, &format!("  {name}"));
                }
            }
        }
        if let Some(with) = reader.and_then(crate::io::Reader::recorded_with) {
            heading(ui, RECORDED_WITH.to_owned());
            for text in recorded_with_lines(&with, limit) {
                line(ui, &text);
            }
        }
    });
    response.response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label.as_str()));
}

fn notices(ui: &mut egui::Ui, shown: &Shown<'_>, kit: &Kit, acts: &mut Vec<Act>) {
    let app = shown.app;
    let mut lines: Vec<(String, Severity, Option<(&'static str, Act)>)> = Vec::new();
    if app.campaigns().shown().is_some() && app.location() == Location::Analytics {
        let folders = app.folders();
        let folder_notice = if folders.game.is_none() {
            Some(GAME_FOLDER_NOTICE)
        } else if folders.user.is_none() {
            Some(USER_FOLDER_NOTICE)
        } else {
            None
        };
        if let Some(text) = folder_notice {
            lines.push((
                text.to_owned(),
                Severity::Warning,
                Some((OPEN_FOLDER_SETTINGS, Act::app(AppEvent::Go(Location::Settings(app_state::app::Section::Folders))))),
            ));
        }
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
    if let app_state::map::Window::Failed { why } = app.popout().state() {
        lines.push((format!("{}: {why}", crate::map::POPOUT_STOPPED), Severity::Error, Some((TRY_AGAIN, Act::app(AppEvent::PopOut(app_state::map::PopOutEvent::Retry))))));
    }
    if let Some(why) = app.popout().refused() {
        lines.push((format!("{}: {why}", crate::map::NOT_MOVED), Severity::Error, Some((TRY_AGAIN, Act::app(AppEvent::PopOut(app_state::map::PopOutEvent::Retry))))));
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

fn empty_analytics_page(ui: &mut egui::Ui, kit: &Kit, editing: bool, acts: &mut Vec<Act>) {
    if kit_ui::empty_state(
        ui,
        kit,
        egui::Id::new("empty analytics page"),
        kit_ui::EmptyState {
            icon: crate::icons::Icon::Grid,
            title: EMPTY_PAGE,
            detail: EMPTY_PAGE_DETAIL,
            action: Some((Some(crate::icons::Icon::Plus), ADD_WIDGETS)),
            error: false,
            dashed: editing,
        },
    ) {
        if !editing {
            acts.push(Act::app(AppEvent::Pages(PagesEvent::Edit)));
        }
        acts.push(Act::app(AppEvent::Pages(PagesEvent::Picker)));
    }
}

pub fn map_plate(ui: &mut egui::Ui, kit: &Kit, at: app_state::map::MapSurface, acts: &mut Vec<Act>) {
    let (title, action) = crate::popout::plate(at);
    let pressed = kit_ui::empty_state(
        ui,
        kit,
        egui::Id::new("map plate"),
        kit_ui::EmptyState { icon: crate::icons::Icon::Map, title, detail: "", action: action.map(|label| (None, label)), error: false, dashed: false },
    );
    if pressed && let Some(event) = crate::popout::plate_act(at, None) {
        acts.push(Act::app(event));
    }
}

fn map_refused_note(ui: &mut egui::Ui, kit: &Kit, refused: &str) {
    ui.label(kit.text(refused, TypeRole::Body, kit.c.quiet_ink));
}

fn page(ui: &mut egui::Ui, kit: &Kit, shown: &Shown<'_>, acts: &mut Vec<Act>) {
    let app = shown.app;
    let open = app.campaigns().shown().is_some();
    let shown_role = app.campaigns().shown_role();
    let opening = shown_role.and_then(|role| app.campaigns().slot(role)).is_some_and(|slot| matches!(slot.state(), Campaign::Opening { .. }));
    let failed = shown_role.and_then(|role| app.campaigns().slot(role)).and_then(|slot| match slot.state() {
        Campaign::Failed { why, .. } => Some(why.as_str()),
        _ => None,
    });
    let no_folder = matches!(app.library().state(), Listing::NoFolder);
    let no_library_action = Some(if no_folder { (Some(crate::icons::Icon::Folder), CHOOSE_LIBRARY) } else { (Some(crate::icons::Icon::File), OPEN_RECORDING) });
    let no_campaign_act = if no_folder { Act::PickFolder(crate::settings_page::Folder::Recordings) } else { Act::PickRecording };
    if let (Some(why), Location::Map | Location::Analytics) = (failed, app.location()) {
        if kit_ui::empty_state(
            ui,
            kit,
            egui::Id::new("empty campaign failed"),
            kit_ui::EmptyState {
                icon: crate::icons::Icon::Alert,
                title: NOT_OPENED,
                detail: why,
                action: shown_role.map(|_| (None, TRY_AGAIN)),
                error: true,
                dashed: false,
            },
        ) && let Some(role) = shown_role
        {
            acts.push(Act::app(AppEvent::Campaign(role, CampaignEvent::Retry)));
        }
        return;
    }
    let elsewhere = app.map_place().filter(|at| *at != app_state::map::MapSurface::Page);
    match app.location() {
        Location::Map if elsewhere.is_some() => {
            if let Some(at) = elsewhere {
                map_plate(ui, kit, at, acts);
            }
        }
        Location::Map => match shown.map {
            Some(app_state::map::MapView::Failed { why, .. }) => {
                if kit_ui::empty_state(
                    ui,
                    kit,
                    egui::Id::new("empty map failed"),
                    kit_ui::EmptyState {
                        icon: crate::icons::Icon::Alert,
                        title: crate::map::COULD_NOT_OPEN,
                        detail: why,
                        action: Some((None, TRY_AGAIN)),
                        error: true,
                        dashed: false,
                    },
                ) {
                    acts.push(Act::RetryMap);
                }
            }
            _ if opening => {
                kit_ui::empty_state(
                    ui,
                    kit,
                    egui::Id::new("empty map opening"),
                    kit_ui::EmptyState { icon: crate::icons::Icon::Map, title: OPENING, detail: OPENING_DETAIL, action: None, error: false, dashed: false },
                );
            }
            Some(app_state::map::MapView::Creating { .. }) => {
                kit_ui::empty_state(
                    ui,
                    kit,
                    egui::Id::new("empty map creating"),
                    kit_ui::EmptyState { icon: crate::icons::Icon::Map, title: OPENING, detail: OPENING_DETAIL, action: None, error: false, dashed: false },
                );
            }
            _ if !open => {
                if kit_ui::empty_state(
                    ui,
                    kit,
                    egui::Id::new("empty map no campaign"),
                    kit_ui::EmptyState { icon: crate::icons::Icon::Map, title: NO_CAMPAIGN, detail: NO_CAMPAIGN_DETAIL, action: no_library_action, error: false, dashed: false },
                ) {
                    acts.push(no_campaign_act);
                }
            }
            _ => {
                crate::access::graft(ui, shown.map_access.as_ref(), acts);
                if shown.map_loading {
                    kit.busy(ui, ui.max_rect());
                }
                if let Some(refused) = shown.map_refused {
                    map_refused_note(ui, kit, refused);
                }
            }
        },
        Location::Analytics if opening => {
            kit_ui::empty_state(
                ui,
                kit,
                egui::Id::new("empty analytics opening"),
                kit_ui::EmptyState { icon: crate::icons::Icon::Grid, title: OPENING, detail: "", action: None, error: false, dashed: false },
            );
        }
        Location::Analytics if !open => {
            if kit_ui::empty_state(
                ui,
                kit,
                egui::Id::new("empty analytics no campaign"),
                kit_ui::EmptyState { icon: crate::icons::Icon::Grid, title: NO_CAMPAIGN, detail: NO_CAMPAIGN_DETAIL, action: no_library_action, error: false, dashed: false },
            ) {
                acts.push(no_campaign_act);
            }
        }
        Location::Analytics => {}
        Location::Settings(_) => {}
    }
}

fn detail_modal(ctx: &egui::Context, kit: &Kit, (detail, wrap): (&FailureDetail, bool), acts: &mut Vec<Act>) {
    kit_ui::modal(ctx, kit, "failure details", |ui| {
        kit_ui::heading(ui, kit, &format!("{} · {FAILURE_DETAILS}", detail.title));
        egui::ScrollArea::vertical().id_salt("failure details text").max_height(kit.c.picker_height).show(ui, |ui| {
            crate::settings_page::report(ui, kit, wrap, &detail.detail, egui::Id::new("failure details report"));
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
    fn the_sidebar_pages_take_the_room_the_rest_of_the_sidebar_leaves_and_scroll_only_without_it() {
        let (ratio, row) = (0.45, 32.0);
        let ten = 10.0 * row;
        let room = pages_room(680.0, Some(260.0), ratio, row);
        assert!(room >= ten, "ten pages fit when the campaigns and library below leave room for them: {room}");
        assert_eq!(room, 420.0, "the list may grow into all the room below it is not using");
        assert_eq!(pages_room(680.0, Some(600.0), ratio, row), 680.0 * ratio, "when the rest of the sidebar needs the room, the list keeps its share and scrolls");
        assert_eq!(pages_room(680.0, None, ratio, row), 680.0 * ratio, "before the rest is measured the list takes its share");
        assert_eq!(pages_room(40.0, Some(600.0), ratio, row), row, "and never less than one row");
    }

    fn test_app(width: u16) -> App {
        use app_state::app::Start;
        use app_state::notice::Restored;
        let mut settings = app_state::settings::Settings::default();
        settings.sidebar.width = width;
        App::new(Start {
            catalogue: crate::catalogue::build(),
            pages: Restored::Missing,
            settings: Restored::Read(settings),
            notes: Restored::Missing,
            updates_off: None,
            content_ready: true,
            launch: None,
            session: app_state::settings::Folders::default(),
            set_aside: app_state::settings::Folders::default(),
            built_in_themes: vec![app_state::settings::DEFAULT_THEME.to_owned()],
            paths: app_state::settings::PathSyntax::Unix,
            grid: app_state::layout::GridMetrics { row: 16.0, gap: 8.0 },
        })
        .0
    }

    #[test]
    fn a_double_click_on_the_rail_resets_the_sidebar_width() {
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let app = test_app(320);
        let panel = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 600.0));
        let on_rail = egui::pos2(panel.right() - kit.c.rail_width * 0.5, 300.0);
        let button = |pressed| egui::Event::PointerButton { pos: on_rail, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let frame = |time: f64, events: Vec<egui::Event>| {
            let mut acts = Vec::new();
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), time: Some(time), events, ..Default::default() }, |ui| rail(ui, &kit, panel, &app, &mut acts));
            out.textures_delta.clear();
            acts
        };
        frame(0.0, vec![egui::Event::PointerMoved(on_rail)]);
        let once = frame(0.05, vec![button(true), button(false)]);
        assert!(once.is_empty(), "one click changes nothing: {once:?}");
        let twice = frame(0.1, vec![button(true), button(false)]);
        let reset = f32::from(app_state::settings::Settings::default().sidebar.width);
        let widths: Vec<u16> = twice
            .iter()
            .filter_map(|act| match act {
                Act::App(event) => match event.as_ref() {
                    AppEvent::Settings(settings) => Some(settings.sidebar.width),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        assert_eq!(widths, [reset as u16], "a double-click puts the sidebar back to its default width: {twice:?}");
    }

    fn empty_shown<'a>(app: &'a App, empty: &'a BTreeMap<Arc<str>, egui::TextureId>, unavailable: &'a BTreeMap<ViewRef, String>, refused: &'a crate::settings_page::DraftRefused, map_inputs: crate::map_gear::Inputs<'a>) -> Shown<'a> {
        Shown {
            app,
            map: None,
            map_refused: None,
            map_loading: false,
            map_tile: None,
            grid_height: 0.0,
            semantics: &[],
            spots: &[],
            tooltips: &[],
            tooltip_art: empty,
            country_flags: empty,
            row_choices: None,
            cells: None,
            unavailable,
            header: None,
            diagnostics: None,
            draft_refused: refused,
            detail: None,
            icon_menu: None,
            fonts: None,
            pointer: None,
            announcement: None,
            map_access: None,
            details: &[],
            aircraft: None,
            prepared: None,
            recording: None,
            export: crate::export::dialog::Shown::default(),
            map_inputs,
            encoders: None,
        }
    }

    #[test]
    fn the_setup_note_takes_a_missing_game_folder_to_folder_settings() {
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let app = test_app(232);
        assert!(app.folders().game.is_none(), "the test starts with no game folder");
        let (empty, unavailable, refused) = (BTreeMap::new(), BTreeMap::new(), crate::settings_page::DraftRefused::default());
        let (game, mods) = (crate::map_settings::GameSettings::default(), crate::map_mods::Mods::default());
        let shown = empty_shown(&app, &empty, &unavailable, &refused, crate::map_gear::Inputs { game: &game, countries: &[], mods: &mods });
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(232.0, 700.0));
        let frame = |events: Vec<egui::Event>| {
            let (mut search, mut acts) = (String::new(), Vec::new());
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| sidebar(ui, &kit, &shown, &mut search, &mut acts));
            out.textures_delta.clear();
            let note = out.platform_output.accesskit_update.and_then(|update| update.nodes.iter().find(|(_, node)| node.label() == Some(SETUP_NOTE)).and_then(|(_, node)| node.bounds()));
            (note, acts)
        };
        frame(Vec::new());
        let (note, _) = frame(Vec::new());
        let note = note.expect("the sidebar offers the setup note while the game folder is missing");
        let at = egui::pos2(((note.x0 + note.x1) / 2.0) as f32, ((note.y0 + note.y1) / 2.0) as f32);
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame(vec![egui::Event::PointerMoved(at), press(true)]);
        let (_, acts) = frame(vec![press(false)]);
        assert!(acts.contains(&Act::app(AppEvent::Go(Location::Settings(app_state::app::Section::Folders)))), "the note opens Settings › Folders: {acts:?}");
    }

    fn listed_app(open: &[&str], library: &[&str]) -> App {
        use app_state::library::{Entry, LibraryEffect};
        use app_state::session::{CampaignEffect, Recording, RecordingId};
        let mut settings = app_state::settings::Settings::default();
        settings.folders.recordings = Some(std::path::PathBuf::from("/recordings"));
        let (mut app, effects) = App::new(app_state::app::Start {
            catalogue: crate::catalogue::build(),
            pages: app_state::notice::Restored::Missing,
            settings: app_state::notice::Restored::Read(settings),
            notes: app_state::notice::Restored::Missing,
            updates_off: None,
            content_ready: true,
            launch: None,
            session: app_state::settings::Folders::default(),
            set_aside: app_state::settings::Folders::default(),
            built_in_themes: vec![app_state::settings::DEFAULT_THEME.to_owned()],
            paths: app_state::settings::PathSyntax::Unix,
            grid: app_state::layout::GridMetrics { row: 16.0, gap: 8.0 },
        });
        let token = effects.iter().find_map(|effect| match effect {
            app_state::app::AppEffect::Library(LibraryEffect::List { token, .. }) => Some(*token),
            _ => None,
        });
        let at = |name: &str| std::path::PathBuf::from(format!("/recordings/{name}.battleplan"));
        let entries = library.iter().map(|name| Entry { id: RecordingId(format!("id-{name}")), path: at(name), name: (*name).to_owned(), unread: None }).collect();
        assert!(app.step(AppEvent::Library(LibraryEvent::Listed { token: token.expect("the folder is read at start"), entries })).applied());
        for name in open {
            let effects = app.step(AppEvent::Open(at(name))).effects();
            let (role, token) = effects
                .iter()
                .find_map(|effect| match effect {
                    app_state::app::AppEffect::Campaign(role, CampaignEffect::Open { token, .. }) => Some((*role, *token)),
                    _ => None,
                })
                .expect("an open request");
            let branch = Branch { id: 0, extent: playback_clock::Extent { first: 0, last: 10 }, gaps: Vec::new(), fork: None, joins: Vec::new(), main: true };
            let recording = Recording { id: RecordingId(format!("id-{name}")), revision: String::new(), path: at(name), name: (*name).to_owned(), player_slot: None, branches: vec![branch], notices: Vec::new() };
            assert!(app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording })).applied());
        }
        app
    }

    #[test]
    fn one_campaign_search_filters_both_lists_clears_and_enter_takes_the_sole_match() {
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let runs: Vec<String> = (0..12).map(|at| format!("run {at:02}")).collect();
        let mut library = vec!["alpha", "bravo", "charlie"];
        library.extend(runs.iter().map(String::as_str));
        let app = listed_app(&["charlie"], &library);
        let (empty, unavailable, refused) = (BTreeMap::new(), BTreeMap::new(), crate::settings_page::DraftRefused::default());
        let (game, mods) = (crate::map_settings::GameSettings::default(), crate::map_mods::Mods::default());
        let shown = empty_shown(&app, &empty, &unavailable, &refused, crate::map_gear::Inputs { game: &game, countries: &[], mods: &mods });
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(260.0, 2400.0));
        type Node = (String, Option<String>, Option<egui::Pos2>);
        let frame = |search: &mut String, events: Vec<egui::Event>| -> (Vec<Node>, Vec<Act>) {
            let mut acts = Vec::new();
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| sidebar(ui, &kit, &shown, search, &mut acts));
            out.textures_delta.clear();
            let nodes = out
                .platform_output
                .accesskit_update
                .map(|update| {
                    update
                        .nodes
                        .iter()
                        .filter_map(|(_, node)| node.label().or(node.value()).map(|label| (label.to_owned(), node.description().map(str::to_owned), node.bounds().map(|at| egui::pos2(((at.x0 + at.x1) / 2.0) as f32, ((at.y0 + at.y1) / 2.0) as f32)))))
                        .collect()
                })
                .unwrap_or_default();
            (nodes, acts)
        };
        let has = |nodes: &[Node], label: &str| nodes.iter().any(|(at, ..)| at == label);
        let mut search = String::new();
        frame(&mut search, Vec::new());
        let (all, _) = frame(&mut search, Vec::new());
        assert!(has(&all, &shown_campaign("charlie")), "the open campaign is listed: {all:?}");
        assert!(has(&all, "alpha") && has(&all, "bravo") && !has(&all, "charlie"), "the library lists only recordings not open: {all:?}");
        assert!(has(&all, &format!("Collapse {LIBRARY} 14")), "its heading counts them");
        assert!(has(&all, "run 07") && !has(&all, "run 08") && has(&all, SHOW_MORE), "ten first, then Show more: {all:?}");
        let more = all.iter().find(|(label, ..)| label == SHOW_MORE).and_then(|(.., at)| *at).expect("Show more is drawn");
        let click = |at: egui::Pos2, pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame(&mut search, vec![egui::Event::PointerMoved(more), click(more, true)]);
        frame(&mut search, vec![click(more, false)]);
        let (shelf, _) = frame(&mut search, Vec::new());
        assert!(has(&shelf, "run 11") && !has(&shelf, SHOW_MORE), "Show more lists the rest: {shelf:?}");

        search.push_str("char");
        frame(&mut search, Vec::new());
        let (char_found, _) = frame(&mut search, Vec::new());
        assert!(has(&char_found, &shown_campaign("charlie")) && !has(&char_found, "alpha") && !has(&char_found, "bravo"), "one query filters both lists: {char_found:?}");
        let field = char_found.iter().find(|(label, ..)| label == SEARCH).expect("the search field");
        assert_eq!(field.1.as_deref(), Some("Press Enter to show charlie."), "the sole match is said on the field");
        let clear = char_found.iter().find(|(label, ..)| label == CLEAR_SEARCH).and_then(|(.., at)| *at).expect("a filled search offers Clear search");
        frame(&mut search, vec![egui::Event::PointerMoved(clear), click(clear, true)]);
        frame(&mut search, vec![click(clear, false)]);
        assert!(search.is_empty(), "Clear search empties the field");
        assert!(ctx.memory(|memory| memory.has_focus(search_id())), "and gives it the keyboard");

        search.push_str("zz");
        frame(&mut search, Vec::new());
        let (none, _) = frame(&mut search, Vec::new());
        assert!(has(&none, &no_match("zz")), "nothing found says so: {none:?}");
        frame(&mut search, vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]);
        assert!(search.is_empty(), "Escape clears a filled search");

        search.push_str("alp");
        ctx.memory_mut(|memory| memory.request_focus(search_id()));
        frame(&mut search, Vec::new());
        let (_, acts) = frame(&mut search, vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]);
        assert!(acts.contains(&Act::app(AppEvent::Open(std::path::PathBuf::from("/recordings/alpha.battleplan")))), "Enter opens the sole unopened match: {acts:?}");
        assert!(search.is_empty(), "and empties the search");
    }

    #[test]
    fn a_page_row_dragged_below_another_moves_the_page_there() {
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let app = test_app(232);
        let labels: Vec<String> = app.pages().document().pages.iter().map(|page| page.label.clone()).collect();
        assert!(labels.len() >= 3, "the default pages: {labels:?}");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(232.0, 1200.0));
        let frame = |events: Vec<egui::Event>| {
            let mut acts = Vec::new();
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| pages(ui, &kit, &app, None, &mut acts));
            out.textures_delta.clear();
            let centre = |label: &str| {
                out.platform_output.accesskit_update.as_ref().and_then(|update| update.nodes.iter().find(|(_, node)| node.label() == Some(label)).and_then(|(_, node)| node.bounds())).map(|at| egui::pos2(((at.x0 + at.x1) / 2.0) as f32, ((at.y0 + at.y1) / 2.0) as f32))
            };
            let (first, third) = (centre(&labels[0]), centre(&labels[2]));
            (first, third, acts)
        };
        frame(Vec::new());
        let (Some(first), Some(third), _) = frame(Vec::new()) else { panic!("the page rows are drawn") };
        let below = third + egui::vec2(0.0, 2.0);
        let press = |at, pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let mut acts = Vec::new();
        for events in [vec![egui::Event::PointerMoved(first), press(first, true)], vec![egui::Event::PointerMoved(first + egui::vec2(0.0, 12.0))], vec![egui::Event::PointerMoved(below)], vec![press(below, false)]] {
            acts.extend(frame(events).2);
        }
        let first_page = app.pages().document().pages[0].id.clone();
        assert_eq!(acts, [Act::app(AppEvent::Pages(PagesEvent::MovePage(first_page, app_state::pages::Shift::To(2))))], "the first page dropped just below the third lands third");
    }

    #[test]
    fn the_campaigns_heading_opens_a_recording_file() {
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let app = listed_app(&[], &["alpha"]);
        let (empty, unavailable, refused) = (BTreeMap::new(), BTreeMap::new(), crate::settings_page::DraftRefused::default());
        let (game, mods) = (crate::map_settings::GameSettings::default(), crate::map_mods::Mods::default());
        let shown = empty_shown(&app, &empty, &unavailable, &refused, crate::map_gear::Inputs { game: &game, countries: &[], mods: &mods });
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(260.0, 900.0));
        let frame = |events: Vec<egui::Event>| {
            let (mut search, mut acts) = (String::new(), Vec::new());
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| sidebar(ui, &kit, &shown, &mut search, &mut acts));
            out.textures_delta.clear();
            let open = out.platform_output.accesskit_update.and_then(|update| update.nodes.iter().find(|(_, node)| node.label() == Some(OPEN_RECORDING)).and_then(|(_, node)| node.bounds()));
            (open.map(|at| egui::pos2(((at.x0 + at.x1) / 2.0) as f32, ((at.y0 + at.y1) / 2.0) as f32)), acts)
        };
        frame(Vec::new());
        let at = frame(Vec::new()).0.expect("the Campaigns heading offers Open a recording…");
        let click = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame(vec![egui::Event::PointerMoved(at), click(true)]);
        let (_, acts) = frame(vec![click(false)]);
        assert_eq!(acts, [Act::PickRecording], "it asks for a recording file");
    }

    #[test]
    fn a_hidden_sidebar_peeks_on_edge_hover_and_closes_after_its_delay() {
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let app = test_app(232);
        let (empty, unavailable, refused) = (BTreeMap::new(), BTreeMap::new(), crate::settings_page::DraftRefused::default());
        let (game, mods) = (crate::map_settings::GameSettings::default(), crate::map_mods::Mods::default());
        let shown = empty_shown(&app, &empty, &unavailable, &refused, crate::map_gear::Inputs { game: &game, countries: &[], mods: &mods });
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
        let frame = |time: f64, at: egui::Pos2| {
            let mut search = String::new();
            let mut side = SideInput { shown: &shown, brand: None, search: &mut search, peeking: false };
            let mut acts = Vec::new();
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), time: Some(time), events: vec![egui::Event::PointerMoved(at)], ..Default::default() }, |ui| peek(ui, &kit, screen, 232.0, &mut side, &mut acts));
            out.textures_delta.clear();
            let labels: Vec<String> = out.platform_output.accesskit_update.map(|update| update.nodes.iter().filter_map(|(_, node)| node.label().map(str::to_owned)).collect()).unwrap_or_default();
            (side.peeking, labels.iter().any(|label| label == KEEP_SIDEBAR))
        };
        assert_eq!(frame(0.0, egui::pos2(600.0, 300.0)), (false, false), "away from the edge a hidden sidebar stays hidden");
        assert_eq!(frame(0.1, egui::pos2(1.0, 300.0)), (true, true), "on the edge it peeks, offering to keep it shown");
        assert_eq!(frame(0.2, egui::pos2(600.0, 300.0)), (true, true), "it waits a moment after the pointer leaves");
        assert_eq!(frame(0.2 + f64::from(kit.c.peek_close_ms) / 1000.0 + 0.05, egui::pos2(600.0, 300.0)), (false, false), "then it closes");
    }

    #[test]
    fn met_reasons_read_as_their_cause_with_a_count_and_long_lists_collapse() {
        let group = |cause, data: &[&str]| unheld::Group { cause, reason: "the stored layout is unread".into(), data: data.iter().map(|data| ((*data).to_owned(), None)).collect() };
        let overhaul = || Some(unheld::Cause::Mod { name: "Overhaul".into() });
        assert_eq!(unheld_title(&group(overhaul(), &["Fuel"])), "Overhaul changes how Fuel is stored · 1 value");
        assert_eq!(unheld_title(&group(overhaul(), &["Fuel", "Oil"])), "Overhaul changes how 2 values are stored · 2 values");
        assert_eq!(unheld_title(&group(Some(unheld::Cause::Dlc { name: "Naval pack".into() }), &["Ships"])), "Requires Naval pack · 1 value");
        assert_eq!(unheld_title(&group(None, &["Men", "Casualties"])), "the stored layout is unread · 2 values");
        let names: Vec<String> = (0..8).map(|at| format!("Data {at}")).collect();
        assert_eq!(shown_names(&names, 5), ["Data 0", "Data 1", "Data 2", "Data 3", "Data 4", "+3"]);
        let with = crate::io::RecordedWith { game_version: "v1".into(), format: 42, mods: vec!["Overhaul".into()], dlc: Vec::new() };
        assert_eq!(recorded_with_lines(&with, 5), ["Game v1", "Format 42", "Mods · Overhaul"]);
        let with = crate::io::RecordedWith { dlc: (0..24).map(|at| format!("dlc{at:03}_pack")).collect(), ..with };
        assert_eq!(recorded_with_lines(&with, 5), ["Game v1", "Format 42", "Mods · Overhaul", "24 DLC"], "DLC folder identifiers are for the log; the panel counts them");
        let sentence = unheld::Group { cause: None, reason: "This recording holds no localisation.".into(), data: vec![("Name".into(), None), ("Commander".into(), None)] };
        assert_eq!(unheld_title(&sentence), "This recording holds no localisation · 2 values");
    }

    #[test]
    fn recording_details_list_each_reason_once_grouped_by_fact() {
        let notices = [
            Notice::UnrecognisedBuild { version: "build one".into() },
            Notice::Partial { detail: "the recorder stopped".into() },
            Notice::UnrecognisedBuild { version: "build one".into() },
            Notice::UnrecognisedBuild { version: "build two".into() },
            Notice::MapOnly { omits: "every dashboard".into() },
        ];
        assert_eq!(
            detail_groups(&notices),
            vec![
                (GAME_VERSION_UNVERIFIED, vec!["build one".to_owned(), "build two".to_owned()]),
                (PARTIAL_RECORDING, vec!["the recorder stopped".to_owned()]),
                (MAP_AND_BATTLES_ONLY, vec!["every dashboard".to_owned()]),
            ]
        );
        assert_eq!(details_label(0), RECORDING_DETAILS, "nothing to report adds no count");
        assert_eq!(details_label(3), format!("{RECORDING_DETAILS} · 3"));
    }

    #[test]
    fn empty_transport_status_is_gated_at_its_drawn_opacity() {
        let settings = app_state::settings::Settings::default();
        let styled = crate::style::styled(&crate::style::theme(&settings, scene_style::Mode::Dark).unwrap(), 1.0).unwrap();
        let kit = Kit::new(&styled.tokens, &styled.styles, false);
        let ctx = egui::Context::default();
        ctx.set_global_style(crate::style::egui_style(&styled.tokens, &styled.styles, false));
        let mut acts = Vec::new();
        let empty = PlaybackState { sample: None, extent: None, speed: Speed::DEFAULT, gaps: &[], medium: false, narrow: false };
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| playback(ui, &kit, &empty, &mut |_| {}, &mut acts));
        for _ in 0..2 {
            out.textures_delta.clear();
            out = ctx.run_ui(egui::RawInput::default(), |ui| playback(ui, &kit, &empty, &mut |_| {}, &mut acts));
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
            campaign_flag: None,
            shield: None,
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
        let marks = vec![(10, 10, "Fork".to_owned(), false)];
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 60.0))),
            ..Default::default()
        };
        let timeline_state = TimelineState {
            sample: Some(sample),
            extent: Some(extent),
            marks: &marks,
            prepared: None,
            min_width: kit.c.transport_slider_min_width,
        };
        let mut output = ctx.run_ui(raw, |ui| {
            timeline(ui, &kit, &timeline_state, &mut acts);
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
        assert_eq!(wide.header_height, kit.c.header_height);
        assert_eq!(wide.slider_min_width, kit.c.transport_slider_min_width);

        let narrow = chrome_layout(&kit.c, 800.0, true, 232.0);
        assert_eq!(narrow.sidebar_width, 232.0, "the sidebar keeps its width in a narrow window, as the old app did");
        assert_eq!(narrow.sidebar_width + narrow.content_width, 800.0);

        let (least, most) = sidebar_widths();
        assert_eq!(chrome_layout(&kit.c, 1920.0, true, 900.0).sidebar_width, most, "a dragged width is held to the widest the settings allow");
        assert_eq!(chrome_layout(&kit.c, 1920.0, true, 10.0).sidebar_width, least, "and to the narrowest");

        let cramped = chrome_layout(&kit.c, 320.0, true, 232.0);
        assert_eq!(cramped.content_width, kit.c.min_content_width);
        assert_eq!(cramped.sidebar_width + cramped.content_width, 320.0);

        let hidden = chrome_layout(&kit.c, 800.0, false, 232.0);
        assert_eq!(hidden.sidebar_width, 0.0);
        assert_eq!(hidden.content_width, 800.0);
    }

    fn walk_shapes<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
        match shape {
            egui::Shape::Vec(list) => {
                for item in list {
                    walk_shapes(item, out);
                }
            }
            other => out.push(other),
        }
    }

    fn flat_shapes(clipped: &[egui::epaint::ClippedShape]) -> Vec<&egui::Shape> {
        let mut out = Vec::new();
        for item in clipped {
            walk_shapes(&item.shape, &mut out);
        }
        out
    }

    #[test]
    fn transport_buttons_draw_round_accent_play_and_chevron_steps_and_speed_parts() {
        let settings = app_state::settings::Settings::default();
        let styled = crate::style::styled(&crate::style::theme(&settings, scene_style::Mode::Dark).unwrap(), 1.0).unwrap();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.set_fonts(crate::style::fonts());
        ctx.set_global_style(crate::style::egui_style(&styled.tokens, &styled.styles, true));

        let extent = playback_clock::Extent { first: 100, last: 200 };
        let paused = playback_clock::Sample { branch: 0, position: 150.0, playing: false, hours_per_second: 1.0, generation: 0 };
        let playing = playback_clock::Sample { playing: true, ..paused };

        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 80.0));
        let mut acts = Vec::new();
        let state = PlaybackState { sample: Some(paused), extent: Some(extent), speed: Speed::DEFAULT, gaps: &[], medium: false, narrow: false };
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            playback(ui, &kit, &state, &mut |_| {}, &mut acts);
        });
        out.textures_delta.clear();

        let shapes = flat_shapes(&out.shapes);
        let accent = kit.ink(kit.c.primary_band);
        let ring = kit.ink(kit.c.placeholder_band);
        let play_circle = shapes
            .iter()
            .find_map(|shape| match shape {
                egui::Shape::Circle(circle) if circle.fill == accent => Some(circle),
                _ => None,
            })
            .expect("round accent play button drawn");
        assert!((play_circle.radius * 2.0 - kit.c.button_height).abs() < 0.05, "play button diameter is button_height (32px)");
        assert!(
            !shapes.iter().any(|shape| matches!(shape, egui::Shape::Circle(circle) if circle.fill == ring)),
            "paused play button draws no playing ring"
        );

        let first_update = out.platform_output.accesskit_update.expect("accesskit update present");
        let first_labels: Vec<&str> = first_update.nodes.iter().filter_map(|(_, node)| node.label()).collect();
        assert!(first_labels.contains(&PREVIOUS_HOUR), "Previous hour button exposed: {first_labels:?}");
        assert!(first_labels.contains(&PLAY), "Play button exposed while paused: {first_labels:?}");
        assert!(first_labels.contains(&NEXT_HOUR), "Next hour button exposed: {first_labels:?}");
        assert!(first_labels.iter().any(|label| label.starts_with("Playback speed:")), "speed trigger has Playback speed accessible name: {first_labels:?}");
        let group = |label: &str| {
            first_update
                .nodes
                .iter()
                .find(|(_, node)| node.role() == egui::accesskit::Role::Group && node.label() == Some(label))
                .map(|(_, node)| node.clone())
                .unwrap_or_else(|| panic!("a group named {label} for a screen reader: {first_labels:?}"))
        };
        let id_of = |label: &str| first_update.nodes.iter().find(|(_, node)| node.label() == Some(label)).map(|(id, _)| *id).unwrap();
        let section = group(PLAYBACK);
        assert_eq!(section.description(), Some(PLAYBACK_HELP), "the playback section says what its date is and how a date commits");
        let controls = group(PLAYBACK_CONTROLS);
        for button in [PREVIOUS_HOUR, PLAY, NEXT_HOUR] {
            assert!(controls.children().contains(&id_of(button)), "{button} sits in the Playback controls group");
        }
        assert!(section.children().contains(&id_of(PLAYBACK_CONTROLS)), "the controls group sits inside the Playback section");
        assert_eq!((shown_campaign("Plan Z"), show_campaign("Plan Z")), ("Plan Z, shown campaign".to_owned(), "Show Plan Z".to_owned()), "a campaign row says whether it is the shown campaign");

        let playing_state = PlaybackState { sample: Some(playing), ..state };
        let mut out_playing = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            playback(ui, &kit, &playing_state, &mut |_| {}, &mut acts);
        });
        out_playing.textures_delta.clear();
        let playing_shapes = flat_shapes(&out_playing.shapes);
        let ring_circle = playing_shapes
            .iter()
            .find_map(|shape| match shape {
                egui::Shape::Circle(circle) if circle.fill == ring => Some(circle),
                _ => None,
            })
            .expect("playing state draws the accent-soft ring around the play button");
        assert!(
            (ring_circle.radius - (kit.c.button_height * 0.5 + kit.c.play_ring_width)).abs() < 0.05,
            "playing ring extends play_ring_width beyond the play circle"
        );

        let update = out_playing.platform_output.accesskit_update.expect("accesskit update present");
        let labels: Vec<&str> = update.nodes.iter().filter_map(|(_, node)| node.label()).collect();
        assert!(labels.contains(&PAUSE), "Pause button exposed while playing: {labels:?}");
    }

    #[test]
    fn timeline_draws_track_fill_knob_gaps_prepared_hover_and_handles_keyboard() {
        let settings = app_state::settings::Settings::default();
        let styled = crate::style::styled(&crate::style::theme(&settings, scene_style::Mode::Dark).unwrap(), 1.0).unwrap();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.set_fonts(crate::style::fonts());
        ctx.set_global_style(crate::style::egui_style(&styled.tokens, &styled.styles, true));

        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 40.0));
        let mut acts = Vec::new();
        let disabled = TimelineState { sample: None, extent: None, marks: &[], prepared: None, min_width: kit.c.transport_slider_min_width };
        let mut out_disabled = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            timeline(ui, &kit, &disabled, &mut acts);
        });
        out_disabled.textures_delta.clear();
        let knob_ink = kit.ink(kit.c.primary_ink);
        assert!(
            !flat_shapes(&out_disabled.shapes).iter().any(|shape| matches!(shape, egui::Shape::Circle(circle) if circle.fill == knob_ink)),
            "disabled timeline hides the knob"
        );

        let extent = playback_clock::Extent { first: 100, last: 200 };
        let gap_marks = vec![(120, 130, format!("{RECORDING_GAP} · Hour 120–Hour 130"), true)];
        let in_gap = playback_clock::Sample { branch: 0, position: 125.0, playing: false, hours_per_second: 1.0, generation: 0 };
        let active = TimelineState {
            sample: Some(in_gap),
            extent: Some(extent),
            marks: &gap_marks,
            prepared: Some(0.5),
            min_width: kit.c.transport_slider_min_width,
        };
        let mut out_active = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            timeline(ui, &kit, &active, &mut acts);
        });
        out_active.textures_delta.clear();
        let shapes = flat_shapes(&out_active.shapes);
        let track_color = kit.faded(kit.c.timeline_track_band, kit.c.timeline_track_opacity);
        let accent = kit.ink(kit.c.primary_band);
        let prepared_color = kit.faded(kit.c.primary_band, kit.c.timeline_prepared_opacity);
        let warning = kit.ink(kit.c.warning_mark);
        assert!(shapes.iter().any(|s| matches!(s, egui::Shape::Rect(r) if r.fill == track_color && (r.rect.height() - kit.c.timeline_track_height).abs() < 0.05)), "4px track drawn");
        assert!(shapes.iter().any(|s| matches!(s, egui::Shape::Rect(r) if r.fill == accent && (r.rect.height() - kit.c.timeline_track_height).abs() < 0.05)), "4px accent fill drawn");
        assert!(shapes.iter().any(|s| matches!(s, egui::Shape::Rect(r) if r.fill == prepared_color && (r.rect.height() - kit.c.timeline_prepared_height).abs() < 0.05)), "2px prepared strip drawn");
        assert!(shapes.iter().any(|s| matches!(s, egui::Shape::Rect(r) if r.fill == warning && (r.rect.height() - kit.c.timeline_gap_height).abs() < 0.05)), "8px warning gap bar drawn");
        let rest_knob = shapes
            .iter()
            .find_map(|s| match s {
                egui::Shape::Circle(c) if c.fill == knob_ink => Some(c),
                _ => None,
            })
            .expect("white knob drawn");
        let expected_rest_r = kit.c.timeline_knob_size * kit.c.timeline_knob_rest_scale_ratio * 0.5;
        assert!((rest_knob.radius - expected_rest_r).abs() < 0.05, "resting knob radius scales by 0.85");

        let update = out_active.platform_output.accesskit_update.expect("accesskit update");
        let slider_node = update
            .nodes
            .iter()
            .find_map(|(_, node)| (node.role() == egui::accesskit::Role::Slider && node.label() == Some(TIMELINE)).then_some(node))
            .expect("timeline slider accessibility node");
        assert!(
            slider_node.value().is_some_and(|v| v.ends_with(&format!(" · {RECORDING_GAP} · Hour 120–Hour 130"))),
            "aria-valuetext marks a gap as a recording gap and says the gap's dates: {:?}",
            slider_node.value()
        );
        let list = update
            .nodes
            .iter()
            .find(|(_, node)| node.role() == egui::accesskit::Role::List && node.label() == Some(RECORDING_GAPS))
            .map(|(_, node)| node)
            .expect("the gaps are a list a screen reader can reach");
        let items: Vec<&str> = list
            .children()
            .iter()
            .filter_map(|child| update.nodes.iter().find(|(id, _)| id == child))
            .filter(|(_, node)| node.role() == egui::accesskit::Role::ListItem)
            .filter_map(|(_, node)| node.label().or(node.value()))
            .collect();
        assert_eq!(items, [gap_marks[0].2.as_str()], "each gap is an item named Recording gap with its dates and nothing else");

        let hover_pt = egui::pos2(450.0, 20.0);
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::PointerMoved(hover_pt)],
                ..Default::default()
            },
            |ui| {
                timeline(ui, &kit, &active, &mut acts);
            },
        )
        .textures_delta
        .clear();
        let mut out_hover = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::PointerMoved(hover_pt)],
                ..Default::default()
            },
            |ui| {
                timeline(ui, &kit, &active, &mut acts);
            },
        );
        out_hover.textures_delta.clear();
        let hover_shapes = flat_shapes(&out_hover.shapes);
        let hover_knob = hover_shapes
            .iter()
            .find_map(|s| match s {
                egui::Shape::Circle(c) if c.fill == knob_ink => Some(c),
                _ => None,
            })
            .expect("hovered knob drawn");
        let expected_active_r = kit.c.timeline_knob_size * kit.c.timeline_knob_active_scale_ratio * 0.5;
        assert!((hover_knob.radius - expected_active_r).abs() < 0.05, "hovered knob scales up to 1.05");
        let overlay_plate = kit.ink(kit.c.overlay_plate);
        assert!(
            hover_shapes.iter().any(|s| matches!(s, egui::Shape::Rect(r) if r.fill == overlay_plate)),
            "hover readout draws on the overlay surface plate"
        );

        acts.clear();
        let press_pt = egui::pos2(300.0, 20.0);
        let drag_pt = egui::pos2(500.0, 20.0);
        let mut out_down = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![
                    egui::Event::PointerMoved(press_pt),
                    egui::Event::PointerButton { pos: press_pt, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
                ],
                ..Default::default()
            },
            |ui| timeline(ui, &kit, &active, &mut acts),
        );
        out_down.textures_delta.clear();
        assert!(acts.iter().any(|a| matches!(a, Act::App(e) if matches!(e.as_ref(), AppEvent::Playback(PlaybackEvent::ScrubBegin(_))))), "pointer down starts scrub: {acts:?}");

        acts.clear();
        let mut out_move = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::PointerMoved(drag_pt)],
                ..Default::default()
            },
            |ui| timeline(ui, &kit, &active, &mut acts),
        );
        out_move.textures_delta.clear();
        assert!(acts.iter().any(|a| matches!(a, Act::App(e) if matches!(e.as_ref(), AppEvent::Playback(PlaybackEvent::ScrubMove(_))))), "drag move updates scrub: {acts:?}");

        acts.clear();
        let mut out_up = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::PointerButton { pos: drag_pt, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }],
                ..Default::default()
            },
            |ui| timeline(ui, &kit, &active, &mut acts),
        );
        out_up.textures_delta.clear();
        assert!(acts.iter().any(|a| matches!(a, Act::App(e) if matches!(e.as_ref(), AppEvent::Playback(PlaybackEvent::ScrubEnd)))), "pointer release ends scrub: {acts:?}");

        acts.clear();
        let mut out_keys = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events: [
                    egui::Key::ArrowLeft,
                    egui::Key::ArrowRight,
                    egui::Key::PageDown,
                    egui::Key::PageUp,
                    egui::Key::Home,
                    egui::Key::End,
                ]
                .into_iter()
                .map(|key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE })
                .collect(),
                ..Default::default()
            },
            |ui| timeline(ui, &kit, &active, &mut acts),
        );
        out_keys.textures_delta.clear();
        assert_eq!(
            acts,
            vec![
                Act::app(AppEvent::Playback(PlaybackEvent::Step(Step::HourBack))),
                Act::app(AppEvent::Playback(PlaybackEvent::Step(Step::HourOn))),
                Act::app(AppEvent::Playback(PlaybackEvent::Step(Step::DayBack))),
                Act::app(AppEvent::Playback(PlaybackEvent::Step(Step::DayOn))),
                Act::app(AppEvent::Playback(PlaybackEvent::Seek(100))),
                Act::app(AppEvent::Playback(PlaybackEvent::Seek(200))),
            ],
            "keyboard navigation handles arrows, PageUp/PageDown, Home, and End"
        );
    }
}

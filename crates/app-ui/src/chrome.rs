use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use app_state::app::{App, AppEvent, Location};
use app_state::library::Listing;
use app_state::pages::PagesEvent;
use app_state::session::{Branch, Campaign, CampaignEvent, Evidence, Join, Notice, Role};
use egui::Align;
use scene_style::{FamilyStyles, SpaceRole, Tokens, TypeRole};

use crate::components::{self as kit_ui, Kind, Kit, Severity, Size};
use crate::missing::RECORDING_GAP;
use widget_core::date::{format_date_time, game_date};

pub const SEARCH: &str = "Find A Campaign";
pub const SEARCH_SHORT: &str = "Find";

pub fn search_hint(room: f32, width_of: impl Fn(&str) -> f32) -> &'static str {
    if width_of(SEARCH) <= room { SEARCH } else { SEARCH_SHORT }
}
pub const TIMELINE: &str = "Campaign Timeline";
pub const NO_CAMPAIGN: &str = "No Campaign Open";
pub const NO_LIBRARY_FOLDER: &str = "No Recordings Folder";
pub const OPENING: &str = "Opening The Campaign";
pub const UPGRADING_SAVE_FORMAT: &str = "Upgrading save format";
pub use app_base::chrome_host::{DISMISS, OPEN_RECORDING, RECORDING_GAPS, RecordingMeta, Shown, TRY_AGAIN, history_labels};
pub const COVERED_BY_DIALOG: &str = "an open dialog";
pub const COVERED_BY_OVERLAY: &str = "an open menu or panel";
pub const NOTICES: &str = "Notices";
pub const NO_LIBRARY: &str = NO_LIBRARY_FOLDER;
pub const OPEN_REPLAY: &str = "Open a replay…";
#[cfg(windows)]
pub const RECORD_CAMPAIGN: &str = "Record my campaign";
pub const CHOOSE_FOLDER: &str = "Choose Folder";
pub const PLAY: &str = "Play";
pub const PAUSE: &str = "Pause";
pub const COPY_DETAILS: &str = "Copy Details";
pub const CLOSE_DETAILS: &str = "Close";

pub use app_base::ui_types::FailureDetail;

pub const SCANNING: &str = crate::missing::BUSY;
pub const EMPTY_FOLDER: &str = "No Recordings";
pub use crate::popovers::NO_MATCHING_RECORDINGS;
pub const READ_AGAIN: &str = "Read The Folder Again";
pub const LIBRARY_UNREADABLE: &str = "Recordings Folder Unreadable";
pub const HISTORY: &str = "Campaign History";
pub const GOES_ON_FROM: &str = "Goes on from";
pub const AS_RECORDED: &str = "As the recording decides";
pub const NOT_OPENED: &str = "Recording Couldn’t Open";
const NEWER_REPLAY: &str = "Newer Replay Format";
pub const RECORDING_NOT_FOUND: &str = "Recording Not Found";
pub const NOT_FOUND_REASON: &str = "The file was moved, renamed or deleted.";
pub const REMOVE_FROM_LIST: &str = "Remove From List";
pub const EMPTY_PAGE: &str = "No Widgets";
pub const GAME_FOLDER_UNSET: &str = "Game Folder Not Set";
pub const USER_FOLDER_UNSET: &str = "Paradox User Folder Not Set";
pub const GAME_FOLDER_NOTICE: &str = "Country flags and map art aren’t drawn.";
pub const USER_FOLDER_NOTICE: &str = "Mod flags and art aren’t drawn.";
pub const SETTINGS_NOT_SAVED: &str = "Settings Not Saved";
pub const PAGES_NOT_SAVED: &str = "Pages Not Saved";
pub const NOTES_NOT_SAVED: &str = "Notes Not Saved";
pub const SAVING_SETTINGS_AGAIN: &str = "Saving Settings Again";
pub const SAVING_PAGES_AGAIN: &str = "Saving Pages Again";
pub const SAVING_NOTES_AGAIN: &str = "Saving Notes Again";
pub const PAGE_NOT_SAVED: &str = "Not Saved";
pub const POPOUT_STOPPED: &str = "Pop-Out Map Stopped";
pub const POPOUT_NOT_MOVED: &str = "Pop-Out Map Not Moved";
pub const MAP_NOT_FOLLOWING: &str = "Map Not Following Playback";
pub const FINISHED_WITH_WARNING: &str = "Finished With A Warning";
pub const RECORDING_DETAILS: &str = "Recording Details";
pub const GAME_VERSION_UNVERIFIED: &str = "Game Version Unverified";
pub const RECORDING_DAMAGE: &str = "Recording Damage";
pub const PARTIAL_RECORDING: &str = "Partial Recording";
pub const MAP_AND_BATTLES_ONLY: &str = "Map and Battles Only";
pub const MODS: &str = "Mods";
pub const ART: &str = "Art";
pub const RECORDED_WITH: &str = "Recorded With";
pub const OLDER_RECORDING: &str = "Older recording";
pub use app_base::map::{OPEN_FOLDER_SETTINGS, SET_UP_MAP};
pub const CLEAR_SEARCH: &str = "Clear Search";


pub fn unreadable_count(count: usize) -> String {
    format!("{} Unreadable", widget_core::format::counted(count, "Recording", "Recordings"))
}

pub fn open_failure(why: &str, failure: crate::library_controls::Failure) -> kit_ui::Status<'_> {
    use crate::library_controls::Failure;
    match failure {
        Failure::Gone => kit_ui::Status::failed(RECORDING_NOT_FOUND).action(failure.label()).reason(NOT_FOUND_REASON).details(why),
        Failure::Check | Failure::Download | Failure::Reopen | Failure::Updates => kit_ui::Status::failed(NEWER_REPLAY).action(failure.label()),
        Failure::Choose | Failure::Unreadable => chrome_controls::status::failure(NOT_OPENED, failure.label(), why),
    }
}

fn details_line(title: &str, technical: &str) -> crate::frame::LibLine {
    crate::frame::LibLine::Action(chrome_controls::status::DETAILS.to_owned(), crate::frame::Enter::Detail(Box::new(FailureDetail { title: title.to_owned(), detail: technical.to_owned() })))
}

fn status_lines(lines: &mut Vec<crate::frame::LibLine>, shown: &kit_ui::Status<'_>, recover: crate::frame::Enter) {
    use crate::frame::LibLine;
    lines.push(LibLine::Note(shown.title.to_owned(), shown.reason.map(str::to_owned)));
    if let Some(action) = shown.action {
        lines.push(LibLine::Action(action.to_owned(), recover));
    }
    if let Some(technical) = shown.details {
        lines.push(details_line(shown.title, technical));
    }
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

pub use app_base::ui_types::Act;



pub use app_base::ui_types::PopOutShown;

pub use app_base::ui_types::HeaderShown;

pub fn header_country_popover_id(role: Role) -> egui::Id {
    egui::Id::new(("header country popover", role.0))
}

pub use app_base::ui_types::A11y;

pub fn sidebar_widths(factor: f32) -> (f32, f32) {
    let widths = app_state::settings::SIDEBAR_WIDTHS;
    let grown = sidebar_growth(factor);
    (f32::from(*widths.start()) * grown, f32::from(*widths.end()) * grown)
}

pub fn sidebar_growth(factor: f32) -> f32 {
    factor.max(1.0)
}

pub fn sidebar_width(setting: u16, dragged: Option<f32>, factor: f32, room: f32) -> f32 {
    let (least, most) = sidebar_widths(factor);
    dragged.unwrap_or(f32::from(setting) * sidebar_growth(factor)).clamp(least, most).min(room.max(0.0))
}

pub use app_base::ui_types::Out;

pub struct Chrome {
    overlay: crate::overlay::Overlay,
    ctx: egui::Context,
    renderer: egui_wgpu::Renderer,
    time: f64,
    search: String,
    focus_search: bool,
    drafts: BTreeMap<crate::settings_page::Folder, String>,
    scroll_by: f32,
    scroll_direct: f32,
    scroll_to: Option<f32>,
    page_scroll: std::collections::HashMap<app_state::layout::PageId, widget_core::list::SmoothScroll>,
    page_scrolling: bool,
    page_scrolled: bool,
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
    frame: crate::frame::Frame,
    model: Option<crate::frame::Model>,
    kit_rev: u64,
    laid_gen: u64,
    laid_key: Option<(u32, u32, bool, u32, u32, u64)>,
    static_planes: Option<((u64, crate::frame::Look, u64, u64, u32, scene_style::GlassTier, bool), Vec<(Arc<str>, scene_marks::ArtSize)>)>,
    playhead: crate::frame::input::Playhead,
    menus: Vec<crate::menu::Sheet>,
    spotlight: crate::spotlight::Overlay,
    usage: Option<app_base::chrome_host::UsageAsk>,
    inspect: Option<app_base::chrome_host::InspectAsk>,
    editor: Vec<egui::Rect>,
    previews: Vec<crate::add_widgets::Preview>,
    measure: Option<Arc<dyn scene_marks::TextMeasure + Send + Sync>>,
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
            overlay: Default::default(),
            ctx,
            renderer,
            time: 0.0,
            search: String::new(),
            focus_search: false,
            drafts: Default::default(),
            scroll_by: 0.0,
            scroll_direct: 0.0,
            scroll_to: None,
            page_scroll: std::collections::HashMap::new(),
            page_scrolling: false,
            page_scrolled: false,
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
            frame: crate::frame::Frame::default(),
            model: None,
            kit_rev: 0,
            laid_gen: 0,
            laid_key: None,
            static_planes: None,
            playhead: crate::frame::input::Playhead::default(),
            menus: Vec::new(),
            spotlight: crate::spotlight::Overlay::default(),
            usage: None,
            inspect: None,
            editor: Vec::new(),
            previews: Vec::new(),
            measure: None,
            causes: Vec::new(),
        };
        chrome.restyle(tokens, styles, reduced);
        chrome
    }

    pub fn replace_device(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        self.renderer = egui_wgpu::Renderer::new(device, format, egui_wgpu::RendererOptions::default());
        self.kept = None;
        self.static_planes = None;
        self.textures.clear();
        if self.ctx.cumulative_pass_nr() > 0 {
            let atlas = self.ctx.fonts(|fonts| fonts.image());
            self.textures.set.entry(egui::TextureId::default()).or_default().push(egui::epaint::ImageDelta::full(atlas, egui::epaint::TextureAtlas::texture_options()));
        }
    }

    pub fn set_native_texture(&mut self, device: &wgpu::Device, id: Option<egui::TextureId>, view: &wgpu::TextureView) -> egui::TextureId {
        match id {
            Some(id) => {
                self.renderer.update_egui_texture_from_wgpu_texture(device, view, wgpu::FilterMode::Linear, id);
                id
            }
            None => self.renderer.register_native_texture(device, view, wgpu::FilterMode::Linear),
        }
    }

    pub fn free_native_texture(&mut self, id: egui::TextureId) {
        self.renderer.free_texture(&id);
    }

    pub fn restyle(&mut self, tokens: &Tokens, styles: &FamilyStyles, reduced: bool) {
        self.kept = None;
        self.kit_rev = self.kit_rev.wrapping_add(1);
        self.laid_key = None;
        self.static_planes = None;
        let style = crate::style::egui_style(tokens, styles, reduced);
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            self.ctx.set_style_of(theme, style.clone());
        }
        self.ctx.set_theme(if tokens.mode == scene_style::Mode::Dark { egui::Theme::Dark } else { egui::Theme::Light });
        self.kit = Kit::new(tokens, styles, reduced);
    }

    pub fn refont(&mut self, families: &scene_text::Families) {
        self.kept = None;
        self.kit_rev = self.kit_rev.wrapping_add(1);
        self.laid_key = None;
        self.static_planes = None;
        let catalogue = if families.iter().any(Option::is_some) {
            let bundled = scene_text::Catalogue::bundled_shared();
            let all_bundled = families.iter().flatten().all(|name| bundled.family(name).is_some());
            Some(if all_bundled { bundled } else { scene_text::Catalogue::system() })
        } else {
            None
        };
        self.ctx.set_fonts(crate::style::fonts_for(families, catalogue.as_deref()));
    }

    pub fn kit(&self) -> &Kit {
        &self.kit
    }

    pub fn measure_with(&mut self, text: Arc<dyn scene_marks::TextMeasure + Send + Sync>) {
        self.measure = Some(text);
    }

    pub fn menus(&self) -> &[crate::menu::Sheet] {
        &self.menus
    }

    fn screen(&self, s: f32) -> scene_marks::Rect {
        let shown = self.ctx.content_rect();
        scene_marks::Rect::new(shown.min.x * s, shown.min.y * s, shown.max.x * s, shown.max.y * s)
    }

    pub fn spotlight(&self) -> &crate::spotlight::Overlay {
        &self.spotlight
    }

    pub fn frame(&self) -> (&crate::frame::Frame, Option<&crate::frame::Model>) {
        (&self.frame, self.model.as_ref())
    }

    pub fn context(&self) -> &egui::Context {
        &self.ctx
    }

    pub fn catalogue_previews(&self) -> &[crate::add_widgets::Preview] {
        &self.previews
    }

    pub fn scroll_to(&mut self, points: f32) {
        self.scroll_to = Some(points);
        self.scroll_by = 0.0;
        self.scroll_direct = 0.0;
    }

    pub fn scroll_by(&mut self, points: f32) {
        self.scroll_by += points;
    }

    pub fn scroll_by_direct(&mut self, points: f32) {
        self.scroll_direct += points;
    }

    pub fn scrolling(&self) -> bool {
        self.page_scrolling || self.scroll_by != 0.0 || self.scroll_direct != 0.0
    }

    pub fn chrome_scrolling(&self) -> bool {
        self.frame.scroll.moving() || crate::menu::host::any_scrolling(&self.ctx, &self.menus)
    }

    pub fn scrolled_this_frame(&self) -> bool {
        self.page_scrolled
    }

    pub fn focus_search(&mut self) {
        self.focus_search = true;
    }

    pub fn find(&self, label: &str) -> Option<egui::Pos2> {
        self.found(label).and_then(|node| node.bounds).map(|bounds| bounds.center())
    }

    fn found(&self, label: &str) -> Option<A11y> {
        let tree = self.tree();
        let named = |node: &&A11y| (node.label.as_deref() == Some(label) || node.value.as_deref() == Some(label)) && node.bounds.is_some();
        tree.iter().filter(named).rfind(|node| !["Label", "Group", "TextRun"].contains(&node.role.as_str())).or_else(|| tree.iter().filter(named).next_back()).cloned()
    }

    pub fn cover(&self, label: &str, at: egui::Pos2) -> Option<&'static str> {
        let top = self.ctx.layer_id_at(at)?;
        let own = self.found(label).and_then(|node| {
            self.ctx.viewport(|viewport| {
                let held = |widgets: &egui::WidgetRects| widgets.layers().find_map(|(layer, rects)| rects.iter().any(|rect| rect.id.value() == node.id.0).then_some(*layer));
                held(&viewport.this_pass.widgets).or_else(|| held(&viewport.prev_pass.widgets))
            })
        });
        if own == Some(top) {
            return None;
        }
        self.ctx.memory(|memory| {
            let place = |layer: egui::LayerId| (layer.order, memory.layer_ids().position(|held| held == layer));
            match (own, memory.top_modal_layer()) {
                (Some(layer), Some(_)) if !memory.is_above_modal_layer(layer) => Some(COVERED_BY_DIALOG),
                (None, Some(modal)) if top == modal => Some(COVERED_BY_DIALOG),
                (Some(layer), _) if place(top) > place(layer) => Some(COVERED_BY_OVERLAY),
                _ => None,
            }
        })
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

    fn speed_keys(&self, shown: &Shown<'_>) -> bool {
        let app = shown.app;
        app.campaigns().shown().is_some()
            && matches!(app.location(), Location::Map | Location::Analytics)
            && !kit_ui::any_popover_open(&self.ctx)
            && self.ctx.memory(|memory| memory.top_modal_layer().is_none())
            && crate::arrange::editing(app).is_none_or(|(_, panel)| matches!(panel, app_state::pages::Panel::Closed))
            && self.frame.laid.as_ref().is_some_and(|laid| crate::frame::input::speed_keys_live(&self.ctx, laid))
    }

    fn keep(&mut self, shown: &Shown<'_>, frame: crate::kept::Frame, ppp: f32) -> Option<Out> {
        let moving = self.frame.motion.moving();
        let Self { ctx, kept, seen, work, published, mirror, time, fresh, playhead, model, .. } = self;
        let held = kept.as_mut()?;
        if !held.quiet || held.due.is_some_and(|due| due <= *time) || !held.inputs.same(shown, frame, ctx.pointer_hover_pos()) {
            return None;
        }
        let now = crate::kept::Now::of(shown.app.sample(), *time);
        let mut redrawn = Vec::new();
        for (at, piece) in held.pieces.iter().enumerate() {
            let drawn = piece.piece.draw(ctx, now);
            work.shaped += u32::try_from(crate::kept::texts(&drawn.shapes).count()).unwrap_or(u32::MAX);
            if drawn.shapes != piece.shapes || drawn.node != piece.node {
                if !seen.knows(crate::kept::glyphs(&drawn.shapes)) {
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
        if let Some(timeline) = model.as_ref().and_then(|model| model.timeline.as_ref()) {
            nodes.extend(playhead.moved(timeline));
        }
        work.nodes = u32::try_from(nodes.len()).unwrap_or(u32::MAX);
        let accesskit_update = (!nodes.is_empty()).then(|| egui::accesskit::TreeUpdate { nodes, tree: None, tree_id: egui::accesskit::TreeId::ROOT, focus: held.focus });
        if let Some(update) = &accesskit_update {
            mirror.apply(update);
        }
        *fresh = true;
        let platform = egui::PlatformOutput { cursor_icon: held.cursor, accesskit_update, ..Default::default() };
        let repaint = if held.animated() || moving { Some(0.0) } else { held.due.map(|due| (due - *time).max(0.0)) };
        Some(Out { acts: Vec::new(), scroll: held.scroll, repaint, central: held.central, typing: held.typing, speed_keys: held.speed_keys, platform })
    }

    fn lay(&mut self, shown: &Shown<'_>, size: crate::shell::Pixels, scale: f32, dt: f32) {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32) / scale);
        let model = shell_model(&self.ctx, &self.kit, shown, screen, (&mut self.frame, &self.search), dt);
        let rule = matches!(shown.app.page(), Location::Map | Location::Analytics) && shown.app.campaigns().shown().is_some();
        let current = model.side.as_ref().and_then(|side| side.pages.iter().position(|page| page.current));
        let key = (screen.width().to_bits(), screen.height().to_bits(), rule, self.frame.scroll.pages.to_bits(), self.frame.scroll.library.to_bits(), self.kit_rev);
        if self.laid_key == Some(key)
            && current == self.frame.current_page
            && self.frame.laid.is_some()
            && self.model.as_ref().is_some_and(|prev| prev.same_layout(&model))
        {
            self.model = Some(model);
            return;
        }
        let mut laid = crate::frame::lay_out(&model, (screen.width(), screen.height()), &self.kit.tokens, &self.kit.c, shown.text, &self.frame.scroll, rule);
        if current != self.frame.current_page {
            self.frame.current_page = current;
            if let Some(at) = current
                && crate::frame::input::reveal_page(&mut self.frame, &laid, &self.kit.c, at)
            {
                laid = crate::frame::lay_out(&model, (screen.width(), screen.height()), &self.kit.tokens, &self.kit.c, shown.text, &self.frame.scroll, rule);
            }
        }
        self.frame.laid = Some(Arc::new(laid));
        self.laid_gen = self.laid_gen.wrapping_add(1);
        self.laid_key = Some((screen.width().to_bits(), screen.height().to_bits(), rule, self.frame.scroll.pages.to_bits(), self.frame.scroll.library.to_bits(), self.kit_rev));
        self.model = Some(model);
    }

    #[expect(clippy::too_many_arguments, reason = "one frame's whole input to the chrome, each part from a different owner")]
    pub fn run(&mut self, shown: &Shown<'_>, events: Vec<egui::Event>, size: crate::shell::Pixels, pixels_per_point: f32, zoom: f32, dt: f64, focused: bool) -> Out {
        self.time += dt;
        if self.ctx.zoom_factor() != zoom {
            self.ctx.set_zoom_factor(zoom);
        }
        self.work = crate::kept::Work::default();
        let focus_target = self.focus_search.then(|| match shown.app.location() {
            Location::Settings(_) => crate::settings_page::search_id(),
            _ if crate::arrange::editing(shown.app).is_some_and(|(_, panel)| matches!(panel, app_state::pages::Panel::Picker { .. })) => crate::add_widgets::search_id(),
            _ => {
                set_archive(&self.ctx, true);
                if !shown.app.settings().value().sidebar.shown || size[0] as f32 / (pixels_per_point * zoom) < self.kit.c.shell_narrow_below {
                    crate::frame::input::set_sidebar_over(&self.ctx, true);
                }
                search_id()
            }
        });
        self.lay(shown, size, pixels_per_point * zoom, dt as f32);
        let moving = self.frame.motion.moving();
        let layout_moving = self.frame.motion.layout_moving();
        let frame = crate::kept::Frame { size, pixels_per_point, zoom, focused };
        let scrolling_now = self.scrolling() || self.page_scrolled || self.chrome_scrolling();
        let keepable = crate::kept::Inputs::keepable(shown) && !layout_moving && !self.focus_search && !scrolling_now && self.scroll_to.is_none() && !kit_ui::any_popover_open(&self.ctx);
        if events.is_empty()
            && keepable
            && let Some(out) = self.keep(shown, frame, pixels_per_point * zoom)
        {
            self.menus.retain(|sheet| matches!(sheet.layer.order, egui::Order::Middle | egui::Order::Tooltip));
            self.previews.clear();
            return out;
        }
        self.kept = None;
        if let Some(text) = &self.measure {
            crate::menu::measure_with(&self.ctx, Arc::new(widget_core::ctx::Pilled(Arc::clone(text), widget_core::ctx::PillLook::of(&self.kit.tokens))));
        }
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
        if let Some(target) = focus_target {
            self.focus_search = false;
            self.ctx.memory_mut(|memory| memory.request_focus(target));
        }
        let kit = self.kit.clone();
        let search = &mut self.search;
        let drafts = &mut self.drafts;
        let scroll_by = std::mem::take(&mut self.scroll_by);
        let scroll_direct = std::mem::take(&mut self.scroll_direct);
        let scroll_to = self.scroll_to.take();
        let page_id = shown.app.pages().shown().clone();
        let mut scroll = 0.0;
        let settings = shown.app.settings().value();
        let factor = settings.typography.factor();
        let width = sidebar_width(settings.sidebar.width, None, factor, screen.width());
        let model = self.model.take().unwrap_or_else(|| frame_model(&self.ctx, shown, &FrameInputs { float: crate::frame::Float::Docked, width, range: sidebar_widths(factor), search: "", narrow: false, motion: &self.frame.motion }));
        let main = self.frame.laid.as_ref().map_or(screen, |laid| crate::frame::input::egui_rect(laid.main));
        let shell_frame = &mut self.frame;
        let overlay = &mut self.overlay;
        let page_scroll = &mut self.page_scroll;
        let mut page_moving = false;
        let mut page_moved = false;
        let eps = scene_style::scroll_eps(pixels_per_point * zoom);
        let output = self.ctx.run_ui(raw, |ui| {
            let app = shown.app;
            if moving {
                ui.ctx().request_repaint();
            }
            if let Some(header) = shown.header {
                crate::components::picker::store_countries_status(ui.ctx(), header.pending, header.error.clone());
            }
            crate::settings_keys::sync(ui.ctx(), app, &mut acts);
            if !model.full_screen {
                crate::frame::input::interact(ui, shell_frame, crate::frame::input::Wiring { kit: &kit, shown, model: &model, search, acts: &mut acts });
            } else {
                shell_frame.scroll.stop();
            }
            let analytics = app.page() == Location::Analytics && app.campaigns().shown().is_some();
            let empty_analytics = analytics && app.pages().placements().is_empty();
            let mut view = main;
            ui.scope_builder(egui::UiBuilder::new().max_rect(main).id_salt("frame main"), |ui| {
                let response = egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| match app.page() {
                    Location::Analytics if analytics => {
                        let editing = crate::arrange::editing(app).is_some();
                        if empty_analytics {
                            empty_analytics_page(ui, &kit, &mut acts);
                            central = ui.max_rect();
                        } else {
                            let expanded = app.expanded().is_some();
                            let view_h = (ui.max_rect().height() - shown.grid_inset - shown.grid_inset).max(0.0);
                            let max_scroll = (shown.grid_height - view_h).max(0.0);
                            let entry = page_scroll.entry(page_id.clone()).or_default();
                            let before_scroll = entry.current;
                            let desired = if !expanded {
                                let (desired, moving) = step_page_scroll(entry, max_scroll, (scroll_to, scroll_by, scroll_direct), (dt as f32, kit.reduced, eps));
                                page_moving = moving;
                                if page_moving {
                                    ui.ctx().request_repaint();
                                }
                                desired
                            } else {
                                page_moving = false;
                                None
                            };
                            let (rect, offset) = grid(ui, app.pages().shown(), (shown.grid_height, shown.grid_inset, kit.c.caption_resize_edge), 0.0, desired, expanded);
                            if !expanded {
                                sync_page_scroll(entry, offset, max_scroll, desired, &mut page_moving);
                            } else {
                                entry.jump(offset, max_scroll);
                            }
                            page_moved = !expanded && (page_moving || (offset - before_scroll).abs() > f32::EPSILON);
                            central = rect;
                            scroll = offset;
                            crate::access::join(ui, editing);
                            if let Some(tile) = shown.map_tile {
                                ui.scope_builder(egui::UiBuilder::new().max_rect(tile.intersect(rect)).id_salt("tile map access"), |ui| crate::access::graft(ui, shown.map_access.as_ref(), &mut acts));
                                kit_ui::status_over(ui.ctx(), &kit, egui::Id::new("tile map loading"), tile.intersect(rect), map_loading(shown.map_loading.as_deref()).as_ref());
                            }
                        }
                        crate::access::windows(ui, shown.details, pixels_per_point * zoom, &mut acts);
                    }
                    Location::Map | Location::Analytics | Location::Settings(_) => {
                        page(ui, &kit, shown, &mut acts);
                        crate::access::windows(ui, shown.details, pixels_per_point * zoom, &mut acts);
                    }
                });
                if !analytics {
                    central = response.response.rect;
                }
                view = response.response.rect;
            });
            let ctx = ui.ctx().clone();
            if analytics {
                let (list, selected) = match shown.row_choices.and_then(|rows| rows.countries.as_ref()) {
                    Some(choices) => {
                        crate::components::picker::store_countries_status(&ctx, choices.pending, choices.error.clone());
                        (&choices.list[..], choices.shown.as_deref())
                    }
                    None => (shown.header.map_or(&[][..], |header| &header.list), shown.header.and_then(|header| header.chosen.as_ref()).map(|country| country.tag.as_str())),
                };
                let chooser = crate::arrange::CountryChooser { list, rows: shown.row_choices, shown: selected, name: shown.widget_country_name };
                let offer = crate::add_widgets::Offer { unavailable: shown.unavailable, map: shown.map_still };
                crate::arrange::overlays(&ctx, &kit, app, shown.spots, central, shown.cells.as_ref(), &offer, &chooser, shown.icon_menu, &mut acts);
                if crate::arrange::editing(app).is_none() && !shell_frame.motion.grow.moving() {
                    if !matches!(app.frames(), app_state::frame::Frames::Open { .. }) && shown.icon_menu.is_none() && !kit_ui::any_popover_open(&ctx) {
                        crate::popovers::header_tooltips(&ctx, &kit, app, shown.spots, &chooser, shown.pointer);
                    }
                    for (at, (tip, anchor, within)) in shown.tooltips.iter().enumerate() {
                        kit_ui::tooltip(&ctx, &kit, app_base::chrome_host::tooltip_id(at), tip, *anchor, *within, shown.pointer);
                    }
                }
            } else {
                crate::popovers::page_task_overlay(&ctx, &kit, app, &mut acts);
            }
            if let Some(aircraft) = &shown.aircraft
                && aircraft.open
                && shown.app.page() == Location::Map
                && let Some(app_state::map::MapView::Ready { camera, .. }) = shown.map
                && camera.mode == app_state::map::CameraMode::Fly
            {
                crate::details::aircraft::popover(&ctx, &kit, camera, aircraft, shown.header.map_or(&[][..], |header| &header.list[..]), &mut acts);
            }
            let size = crate::export::dialog::match_view(crate::export::dialog::job_of(app).map(|job| &job.target), shown.spots, view.size()) * pixels_per_point * zoom;
            crate::export::dialog::draw(&ctx, &kit, app, &shown.export, Some([size.x.round() as u32, size.y.round() as u32]), &mut acts);
            if let Some(text) = shown.announcement {
                let status = ui.new_child(egui::UiBuilder::new().id_salt("widget announcement").max_rect(egui::Rect::from_min_size(central.min, egui::Vec2::ZERO)));
                ctx.accesskit_node_builder(status.unique_id(), |node| {
                    node.set_role(egui::accesskit::Role::Status);
                    node.set_label(text);
                });
            }
            crate::theme_editor::closing(&ctx, &kit, app);
            match app.location() {
                Location::Settings(section) => {
                    let inputs = crate::settings_page::Inputs { diagnostics: shown.diagnostics, map: &shown.map_inputs, encoders: shown.encoders, version: shown.version };
                    crate::settings_page::modal(&ctx, &kit, app, section, &inputs, drafts, &mut acts);
                }
                Location::Map | Location::Analytics => crate::settings_page::closed(&ctx, &kit),
            }
            crate::settings_page::folder_setup(&ctx, &kit, app, &mut acts);
            crate::theme_editor::panel(&ctx, &kit, app, &crate::theme_editor::Seen { refused: shown.draft_refused, fonts: shown.fonts, uses: shown.uses, inspected: shown.inspected }, &mut acts);
            crate::icon_style::popover(&ctx, &kit, app.settings().value(), &mut acts);
            crate::settings_page::prompt(&ctx, &kit, app, &mut acts);
            if let Some(detail) = shown.detail {
                detail_modal(&ctx, &kit, (detail, shown.app.settings().value().typography.word_wrap), &mut acts);
            }
            if model.full_screen {
                let overlay_shown = crate::overlay::Shown { app, transport: model.bar.transport.as_ref(), timeline: model.timeline.as_ref(), camera: crate::overlay::Shown::camera_of(shown.map), pop_out: false, map_inputs: &shown.map_inputs };
                overlay.show(&ctx, &kit, &overlay_shown, &mut acts);
            }
            crate::menu::host::cover(&ctx, kit.ink(kit.c.scrim_light_band));
            crate::menu::modal::after_frame(&ctx);
        });
        self.model = Some(model);
        self.menus = crate::menu::sheets(&self.ctx);
        self.spotlight = crate::menu::host::spotted(&self.ctx);
        (self.usage, self.inspect, self.editor) = crate::theme_editor::asks(&self.ctx);
        self.previews = crate::add_widgets::previews(&self.ctx);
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
            self.playhead.learn(update, self.model.as_ref().and_then(|model| model.timeline.as_ref()));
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
        let animated = crate::kept::has_animated(&self.ctx);
        let kept_pieces = match crate::kept::split(&self.ctx, shapes) {
            Ok(split) => {
                let mut primitives = Vec::new();
                let mut pieces = Vec::new();
                let now = crate::kept::Now::of(shown.app.sample(), self.time);
                let mut statics = split.statics.into_iter();
                for (piece, clip, drawn_shapes) in split.pieces {
                    primitives.extend(self.ctx.tessellate(statics.next().unwrap_or_default(), ppp));
                    let start = primitives.len();
                    primitives.extend(self.ctx.tessellate(drawn_shapes.iter().cloned().map(|shape| egui::epaint::ClippedShape { clip_rect: clip, shape }).collect(), ppp));
                    let drawn = piece.draw(&self.ctx, now);
                    self.seen.learn(crate::kept::glyphs(&drawn.shapes));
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
                    speed_keys: false,
                    central,
                    scroll,
                    due: repaint.map(|delay| self.time + delay),
                    quiet: acts.is_empty(),
                });
            } else {
                self.primitives = primitives;
            }
        }
        self.causes = self.ctx.repaint_causes().iter().map(|cause| cause.to_string()).collect();
        let speed_keys = self.speed_keys(shown);
        if let Some(kept) = self.kept.as_mut() {
            kept.speed_keys = speed_keys;
        }
        self.page_scrolling = page_moving;
        self.page_scrolled = page_moved;
        let repaint = if animated || page_moving || self.chrome_scrolling() { Some(0.0) } else { repaint };
        Out { acts, scroll, central, typing, speed_keys, repaint, platform: output.platform_output }
    }

    pub fn run_popout(&mut self, shown: &PopOutShown<'_>, events: Vec<egui::Event>, size: crate::shell::Pixels, (pixels_per_point, zoom): (f32, f32), focused: bool) -> Out {
        if self.ctx.zoom_factor() != zoom {
            self.ctx.set_zoom_factor(zoom);
        }
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32) / (pixels_per_point * zoom));
        let mut raw = egui::RawInput { screen_rect: Some(screen), time: Some(shown.time), focused, events, ..Default::default() };
        let viewport = raw.viewports.entry(egui::ViewportId::ROOT).or_default();
        viewport.native_pixels_per_point = Some(pixels_per_point);
        viewport.inner_rect = Some(screen);
        viewport.focused = Some(focused);
        let kit = self.kit.clone();
        let mut acts = Vec::new();
        if let Some(text) = &self.measure {
            crate::menu::measure_with(&self.ctx, Arc::new(widget_core::ctx::Pilled(Arc::clone(text), widget_core::ctx::PillLook::of(&self.kit.tokens))));
        }
        let overlay = &mut self.overlay;
        let mut central = screen;
        let output = self.ctx.run_ui(raw, |ui| {
            let ctx = ui.ctx().clone();
            let full_screen_keys = shown.app.keymap().chords(app_state::keys::Action::FullScreen);
            if ui.input(|input| input.events.iter().any(|event| app_base::input::pressed(event, full_screen_keys))) {
                acts.push(Act::Window(WindowAsk::FullScreen(!shown.full_screen)));
            }
            if !shown.full_screen {
                let bar = popout_bar(&ctx, &kit, shown, screen, &mut acts);
                crate::frame::input::window_edges(ui, shown.maximised, (screen.width(), screen.height()), kit.c.caption_resize_edge, &mut acts);
                central = egui::Rect::from_min_max(egui::pos2(screen.left(), bar.bottom()), screen.max);
            }
            ui.scope_builder(egui::UiBuilder::new().max_rect(central).id_salt("pop-out map"), |ui| egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| match shown.map {
                Some(app_state::map::MapView::Failed { why, .. }) => {
                    let (shown, recover) = map_failure(shown.app, why);
                    failure_plate(ui, &kit, egui::Id::new("pop-out map failed"), &shown, kit_ui::Disclosure::Inline, recover, &mut acts);
                }
                Some(app_state::map::MapView::Creating { .. }) | None => {
                    opening_plate(ui, &kit, egui::Id::new("pop-out map creating"));
                }
                Some(_) => {
                    crate::access::graft(ui, shown.access.as_ref(), &mut acts);
                    if let Some(control) = shown.ring
                        && kit_ui::keyboard_led(ui.ctx())
                    {
                        crate::frame::input::map_ring(ui.ctx(), &kit, control, ui.max_rect());
                    }
                    kit_ui::status_over(ui.ctx(), &kit, egui::Id::new("pop-out map loading"), ui.max_rect(), map_loading(shown.loading.as_deref()).as_ref());
                }
            }));
            if shown.full_screen {
                let sample = shown.app.sample();
                let transport = sample.map(|sample| crate::frame::Transport { playing: sample.playing, can_play: sample.playing || shown.app.playback().extent().is_some_and(|extent| sample.hour() < extent.last), open: true, speed: shown.app.playback().speed().label(), speed_name: shown.app.speed_surface().speed_name(), speed_open: false, paused_by: 0.0, speed_was: None, steps: speed_steps(shown.app, shown.app.speed_scale().level_of(shown.app.chosen_speed()).map_or(0.0, f32::from)) });
                let timeline = timeline_of(shown.app, |position| position, 0.0);
                let overlay_shown = crate::overlay::Shown { app: shown.app, transport: transport.as_ref(), timeline: timeline.as_ref(), camera: crate::overlay::Shown::camera_of(shown.map), pop_out: true, map_inputs: &shown.map_inputs };
                overlay.show(&ctx, &kit, &overlay_shown, &mut acts);
            }
            crate::menu::host::cover(&ctx, kit.ink(kit.c.scrim_light_band));
        });
        self.menus = crate::menu::sheets(&self.ctx);
        self.kept = None;
        self.primitives = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        self.textures.append(output.textures_delta);
        self.screen = Some(egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point: output.pixels_per_point });
        self.fresh = true;
        let animated = crate::kept::take_animated(&self.ctx);
        let repaint = output.viewport_output.get(&egui::ViewportId::ROOT).map(|root| root.repaint_delay).filter(|delay| *delay < std::time::Duration::MAX).map(|delay| delay.as_secs_f64());
        let repaint = if animated { Some(0.0) } else { repaint };
        Out { acts, scroll: 0.0, central, typing: None, speed_keys: false, repaint, platform: output.platform_output }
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

impl app_base::draw_pass::PreparedPass for Chrome {
    fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        _target_size: crate::shell::Pixels,
        _layout: &app_base::draw_pass::DrawLayout,
    ) -> Vec<wgpu::CommandBuffer> {
        Chrome::prepare(self, device, queue, encoder)
    }

    fn render(
        &mut self,
        _device: &wgpu::Device,
        _queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        _target_size: crate::shell::Pixels,
        _clip: Option<app_base::draw_pass::PixelClip>,
    ) {
        Chrome::render(self, encoder, target);
    }
}

impl app_base::chrome_host::ChromeHost for Chrome {
    fn timeline_span(&self) -> Option<playback_clock::Extent> {
        let timeline = self.model.as_ref()?.timeline.as_ref()?;
        let view = self.frame.goal(timeline);
        Some(playback_clock::Extent { first: view.from.floor() as i32, last: view.to.ceil() as i32 })
    }

    fn replace_device(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        Chrome::replace_device(self, device, format);
    }

    fn set_native_texture(&mut self, device: &wgpu::Device, id: Option<egui::TextureId>, view: &wgpu::TextureView) -> egui::TextureId {
        Chrome::set_native_texture(self, device, id, view)
    }

    fn free_native_texture(&mut self, id: egui::TextureId) {
        Chrome::free_native_texture(self, id);
    }

    fn restyle(&mut self, tokens: &Tokens, styles: &FamilyStyles, reduced: bool) {
        Chrome::restyle(self, tokens, styles, reduced);
    }

    fn refont(&mut self, families: &scene_text::Families) {
        Chrome::refont(self, families);
    }

    fn measure_with(&mut self, text: Arc<dyn scene_marks::TextMeasure + Send + Sync>) {
        Chrome::measure_with(self, text);
    }

    fn context(&self) -> &egui::Context {
        Chrome::context(self)
    }

    fn chrome_style(&self) -> scene_style::ChromeStyle {
        self.kit.c
    }

    fn pop_out(&self, device: &wgpu::Device, format: wgpu::TextureFormat) -> Box<dyn app_base::chrome_host::ChromeHost> {
        Box::new(Chrome::new(device, format, &self.tokens(), &scene_style::FamilyStyles::at(scene_style::Scale::ONE), self.reduced()))
    }

    fn tokens(&self) -> Tokens {
        self.kit.tokens.clone()
    }

    fn reduced(&self) -> bool {
        self.kit.reduced
    }

    fn header_flag_size(&self) -> egui::Vec2 {
        crate::components::picker::header_flag_size(&self.ctx, &self.kit)
    }

    fn card_printed(&self, tip: &widget_core::Tooltip) -> Vec<(String, String)> {
        crate::components::card_printed(&self.ctx, &self.kit.c, tip)
    }

    fn any_popover_open(&self) -> bool {
        crate::components::any_popover_open(&self.ctx)
    }

    fn plate_holds_escape(&self) -> bool {
        self.overlay.holds_escape(&self.ctx)
    }

    fn note_input(&self, events: &[egui::Event]) {
        crate::components::note_input(&self.ctx, events);
    }

    fn catalogue_previews(&self) -> &[crate::add_widgets::Preview] {
        Chrome::catalogue_previews(self)
    }

    fn scroll_to(&mut self, points: f32) {
        Chrome::scroll_to(self, points);
    }

    fn scroll_by(&mut self, points: f32) {
        Chrome::scroll_by(self, points);
    }

    fn scroll_by_direct(&mut self, points: f32) {
        Chrome::scroll_by_direct(self, points);
    }

    fn scrolling(&self) -> bool {
        Chrome::scrolling(self)
    }

    fn chrome_scrolling(&self) -> bool {
        Chrome::chrome_scrolling(self)
    }

    fn scrolled_this_frame(&self) -> bool {
        Chrome::scrolled_this_frame(self)
    }

    fn expansion(&self) -> Option<app_base::ui_types::Expansion> {
        self.frame.motion.expansion()
    }

    fn focus_search(&mut self) {
        Chrome::focus_search(self);
    }

    fn dismiss_archive(&mut self) {
        dismiss_archive(&self.ctx);
    }

    fn find(&self, label: &str) -> Option<egui::Pos2> {
        Chrome::find(self, label)
    }

    fn cover(&self, label: &str, at: egui::Pos2) -> Option<&'static str> {
        Chrome::cover(self, label, at)
    }

    fn find_id(&self, label: &str) -> Option<egui::accesskit::NodeId> {
        Chrome::find_id(self, label)
    }

    fn tree(&self) -> Vec<A11y> {
        Chrome::tree(self)
    }

    fn causes(&self) -> &[String] {
        &self.causes
    }

    fn run(&mut self, shown: &Shown<'_>, events: Vec<egui::Event>, size: crate::shell::Pixels, pixels_per_point: f32, zoom: f32, dt: f64, focused: bool) -> Out {
        Chrome::run(self, shown, events, size, pixels_per_point, zoom, dt, focused)
    }

    fn refresh_layout(&mut self, shown: &Shown<'_>, size: crate::shell::Pixels, pixels_per_point: f32, zoom: f32) {
        self.lay(shown, size, pixels_per_point * zoom, 0.0);
    }

    fn moving(&self) -> bool {
        self.frame.motion.moving()
    }

    fn run_popout(&mut self, shown: &PopOutShown<'_>, events: Vec<egui::Event>, size: crate::shell::Pixels, scale: (f32, f32), focused: bool) -> Out {
        Chrome::run_popout(self, shown, events, size, scale, focused)
    }

    fn main_corner(&self) -> f32 {
        self.frame.laid.as_ref().filter(|laid| laid.rule.is_some() && laid.edge.is_some()).map_or(0.0, |_| self.kit.c.shell_join_radius)
    }

    fn build_frame(&mut self, cx: &widget_core::Ctx<'_>, dt: f64, reduced: bool, s: f32, tier: scene_style::GlassTier) -> Option<app_base::chrome_host::BuiltFrame> {
        use crate::frame::paint::{Painter, Plane};
        let c = self.kit.c;
        let keep = if reduced || dt <= 0.0 { 0.0 } else { (-dt * f64::from(c.line_ease_ratio)).exp() };
        let follow = (f64::from(c.line_follow_ahead_ratio), f64::from(c.line_follow_behind_ratio));
        let least = f64::from(c.line_zoom_min_hours_count);
        let timeline = self.model.as_ref().and_then(|model| model.timeline.clone());
        let easing = timeline.as_ref().is_some_and(|timeline| self.frame.ease(timeline, keep, least, follow, f64::from(c.line_snap_ratio))) || self.frame.motion.moving();
        let (Some(laid), Some(model)) = (self.frame.laid.clone(), self.model.as_ref()) else {
            return None;
        };
        let view = model.timeline.as_ref().map(|timeline| self.frame.view(timeline));
        let painter = Painter { laid: &laid, model, look: &self.frame.look, view, cx, c: &c, s, tier, reduced, time: self.time };
        let loading = !reduced && laid.loading_upgrade;
        let peeking = laid.floating();
        let static_key = (self.laid_gen, self.frame.look.clone(), cx.revision, cx.art.revision(), s.to_bits(), tier, reduced);
        let reuse_static = self.static_planes.as_ref().is_some_and(|(held, _)| *held == static_key);
        let mut wants = Vec::new();
        let mut static_wants = Vec::new();
        let mut planes = Vec::with_capacity(Plane::ALL.len());
        for &plane in Plane::ALL {
            let is_static = matches!(plane, Plane::SideBack | Plane::SideGlass | Plane::Top) || (plane == Plane::Side && !loading);
            if is_static && reuse_static {
                continue;
            }
            let (build, art) = painter.build(plane);
            if is_static {
                static_wants.extend(art);
            } else {
                wants.extend(art);
            }
            planes.push((frame_plane(plane), plane.layer(peeking), build));
        }
        if reuse_static {
            if let Some((_, cached)) = &self.static_planes {
                wants.extend(cached.iter().cloned());
            }
        } else {
            wants.extend(static_wants.iter().cloned());
            self.static_planes = Some((static_key, static_wants));
        }
        Some(app_base::chrome_host::BuiltFrame { easing, peeking, planes, wants })
    }

    fn has_menus(&self) -> bool {
        !self.menus.is_empty() || !self.spotlight.is_empty()
    }

    fn campaign_flag(&self) -> Option<widget_core::art::Art> {
        self.model.as_ref().and_then(|model| model.side.as_ref()).and_then(|side| side.campaign.as_ref()).and_then(|campaign| campaign.flag.clone())
    }

    fn drawn_bounds(&self) -> Option<scene_marks::Rect> {
        let reach = self.kit.c.popover_edge + self.kit.c.popover_edge + self.kit.c.popover_edge;
        self.menus.iter().map(|sheet| sheet.rect()).map(|rect| scene_marks::Rect::new(rect.x0 - reach, rect.y0 - reach, rect.x1 + reach, rect.y1 + reach)).reduce(|a, b| scene_marks::Rect::new(a.x0.min(b.x0), a.y0.min(b.y0), a.x1.max(b.x1), a.y1.max(b.y1)))
    }

    fn build_menus(&self, cx: &widget_core::Ctx<'_>, s: f32) -> (scene_marks::Build, Vec<(Arc<str>, scene_marks::ArtSize)>) {
        let painter = crate::menu::paint::Painter { cx, c: &self.kit.c, frame: &self.kit.frame, s };
        painter.build(&self.menus, &self.spotlight, &[], self.screen(s))
    }

    fn probe_frame(&self, cx: &widget_core::Ctx<'_>, s: f32, tier: scene_style::GlassTier) -> Vec<(app_base::chrome_host::FramePlane, scene_marks::Build)> {
        use crate::frame::paint::{Painter, Plane};
        let c = self.kit.c;
        let (Some(laid), Some(model)) = (self.frame.laid.clone(), self.model.as_ref()) else {
            return Vec::new();
        };
        let view = model.timeline.as_ref().map(|timeline| self.frame.view(timeline));
        let painter = Painter { laid: &laid, model, look: &self.frame.look, view, cx, c: &c, s, tier, reduced: self.kit.reduced, time: self.time };
        Plane::ALL.iter().map(|&plane| (frame_plane(plane), painter.build(plane).0)).collect()
    }

    fn probe_menus(&self, cx: &widget_core::Ctx<'_>, s: f32) -> scene_marks::Build {
        let painter = crate::menu::paint::Painter { cx, c: &self.kit.c, frame: &self.kit.frame, s };
        let skip: Vec<egui::Id> = self.menus.iter().filter(|sheet| {
            let rect = crate::menu::egui_rect(sheet.rect());
            sheet.id == crate::theme_editor::id() || self.editor.iter().any(|own| own.intersects(rect))
        }).map(|sheet| sheet.id).collect();
        painter.build(&self.menus, &crate::spotlight::Overlay::default(), &skip, self.screen(s)).0
    }

    fn usage_ask(&self) -> Option<app_base::chrome_host::UsageAsk> {
        self.usage.clone()
    }

    fn inspect_ask(&self) -> Option<app_base::chrome_host::InspectAsk> {
        self.inspect.clone()
    }

    fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder) -> Vec<wgpu::CommandBuffer> {
        Chrome::prepare(self, device, queue, encoder)
    }

    fn render(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        Chrome::render(self, encoder, target);
    }
}

pub use app_base::ui_types::WindowAsk;

fn frame_plane(plane: crate::frame::paint::Plane) -> app_base::chrome_host::FramePlane {
    use crate::frame::paint::Plane;
    match plane {
        Plane::SideBack => app_base::chrome_host::FramePlane::SideBack,
        Plane::SideTint => app_base::chrome_host::FramePlane::SideTint,
        Plane::Side => app_base::chrome_host::FramePlane::Side,
        Plane::SideGlass => app_base::chrome_host::FramePlane::SideGlass,
        Plane::Bar => app_base::chrome_host::FramePlane::Bar,
        Plane::BarGlass => app_base::chrome_host::FramePlane::BarGlass,
        Plane::Top => app_base::chrome_host::FramePlane::Top,
    }
}

pub fn country_popover(ctx: &egui::Context, kit: &Kit, header: &HeaderShown, trigger: egui::Rect, acts: &mut Vec<Act>) {
    use app_state::country::HeaderEvent;
    use crate::components::picker::{self, PickerAction, PickerConfig};
    use crate::header::FIND_COUNTRY;

    let pop_id = header_country_popover_id(header.role);
    if !kit_ui::popover_is_open(ctx, pop_id) {
        return;
    }
    let mut entries = Vec::with_capacity(header.list.len());
    for country in header.list.iter() {
        let selected = !header.gone && header.chosen.as_ref().is_some_and(|chosen| chosen.slot == country.slot && chosen.tag == country.tag);
        entries.extend(picker::country_entry(country, selected));
    }
    let gone_notes: Vec<String> = if header.gone { header.chosen.as_ref().map(|chosen| chosen.tag.clone()).into_iter().collect() } else { Vec::new() };
    let config = kit_ui::PopoverConfig::new(pop_id, kit_ui::AnchorRect::of(trigger), COUNTRIES)
        .align(kit_ui::PopoverAlign::Start)
        .width(kit.c.country_menu_width)
        .padding(egui::Vec2::splat(kit.menu.picker_pad))
        .opener(kit_ui::popover_opener(ctx, pop_id));
    let out = crate::menu::popover(ctx, kit, config, |m| {
        let picked = picker::picker(
            m,
            PickerConfig {
                id: pop_id.with("list"),
                search_label: FIND_COUNTRY,
                search_placeholder: FIND_COUNTRY,
                max_height: m.kit.menu.picker_row_height * kit.c.picker_shown_rows_count as f32,
                multi: false,
                loading: header.pending && header.list.is_empty(),
                error: header.error.as_deref(),
                empty_message: crate::popovers::NO_COUNTRIES_HERE,
                no_match: picker::NO_MATCHING_COUNTRIES,
                gone: &gone_notes,
                autofocus_search: true,
                head: None,
                retry: true,
            },
            &entries,
        );
        if let Some(action) = picked {
            match action {
                PickerAction::Retry => acts.push(Act::RetryCountries),
                PickerAction::Details(detail) => acts.push(Act::ShowDetail(FailureDetail { title: picker::COUNTRIES_UNAVAILABLE.to_owned(), detail })),
                PickerAction::Unset => return,
                PickerAction::Choose(tag) => {
                    if let Some(country) = header.list.iter().find(|country| country.tag == tag) {
                        acts.push(Act::app(AppEvent::Header(header.role, HeaderEvent::Pick { tag: country.tag.clone(), slot: country.slot })));
                    }
                }
            }
            m.scope.close();
        }
    });
    if out.closed {
        kit_ui::popover_close(ctx, pop_id, false);
    }
}

pub fn country_chip(header: &HeaderShown, open: bool) -> crate::frame::CountryChip {
    use crate::header::{CHOOSE_COUNTRY, HEADER};
    let shown = header.chosen.as_ref();
    let tail = shown.map_or_else(|| CHOOSE_COUNTRY.to_owned(), crate::header::Country::label);
    let (title, note) = match shown {
        Some(country) if header.gone => (country.tag.clone(), Some(NOT_AT_THIS_DATE.to_owned())),
        Some(country) => {
            if country.display_name().is_none() && let Some(why) = &country.name_missing {
                crate::missing::met("Country Names", why, None);
            }
            (country.title(), None)
        }
        None => (CHOOSE_COUNTRY.to_owned(), None),
    };
    let flag = shown.filter(|_| !header.pending).map(|country| match &country.art {
        Some(art) => widget_core::art::Art::new(Arc::clone(art), country.tag.as_str()),
        None => widget_core::art::Art::missing(&country.tag, header.flag.as_ref().and_then(|flag| flag.as_ref().err()).map_or(crate::header::NO_FLAG, String::as_str)),
    });
    crate::frame::CountryChip { title, note, flag, spoken: format!("{HEADER}: {tail}"), open }
}

pub const SETTINGS: &str = "Settings";
pub const OPEN_RECORDER: &str = "Open BattlePlan Recorder";
pub const CAMPAIGN_MAP: &str = "Campaign Map";
pub const ANALYTICS: &str = "Analytics";
pub const COUNTRIES: &str = "Countries";
pub const LIBRARY: &str = "Archive";
pub const HIDE_SIDEBAR: &str = "Hide Sidebar";
pub const KEEP_SIDEBAR: &str = "Keep the sidebar shown";
pub const RESIZE_SIDEBAR: &str = "Resize Sidebar";
pub const PAGE_ACTIONS: &str = "Page Actions";
pub const MODS_COUNT: &str = "Mods";
pub const ONE_MOD: &str = "Mod";
pub const NO_MODS: &str = "No Mods";

fn from_right(x: f32, middle: f32, size: egui::Vec2) -> egui::Rect {
    egui::Align2::RIGHT_CENTER.anchor_size(egui::pos2(x, middle), size)
}

pub(crate) fn changed_settings(app: &App, change: impl FnOnce(&mut app_state::settings::Settings)) -> Act {
    let mut next = app.settings().value().clone();
    change(&mut next);
    Act::app(AppEvent::Settings(next))
}

pub(crate) fn sidebar_shown(app: &App, shown: bool) -> Act {
    changed_settings(app, |settings| settings.sidebar.shown = shown)
}

fn focus_inset(ui: &egui::Ui, kit: &Kit, rect: egui::Rect, radius: egui::CornerRadius) {
    chrome_controls::focus::paint_ring(ui, &kit.tokens, rect, radius, true);
}

pub use app_base::ui_types::app_name;

pub(crate) fn clear_search_id() -> egui::Id {
    egui::Id::new("library clear search")
}

pub fn saved_in(folder: &std::path::Path) -> String {
    let name = folder.file_name().map_or_else(|| folder.display().to_string(), |name| name.to_string_lossy().into_owned());
    format!("New recordings are saved in {name}.")
}

fn archive_id() -> egui::Id {
    egui::Id::new("campaign archive")
}

pub(crate) fn set_archive(ctx: &egui::Context, open: bool) {
    ctx.data_mut(|data| {
        data.insert_temp(archive_id(), open);
        data.insert_temp(archive_id().with("focus"), open);
        if !open {
            data.insert_temp(clear_search_id(), true);
        }
    });
    if !open {
        ctx.memory_mut(|memory| memory.surrender_focus(search_id()));
    }
    ctx.request_repaint();
}

pub(crate) fn dismiss_archive(ctx: &egui::Context) {
    set_archive(ctx, false);
    ctx.data_mut(|data| data.remove_temp::<bool>(archive_id()));
    crate::frame::input::set_sidebar_over(ctx, false);
}

fn peek_id() -> egui::Id {
    egui::Id::new("sidebar peek")
}

fn peeking(ctx: &egui::Context, kit: &Kit, screen: egui::Rect, width: f32, resized: bool) -> bool {
    let c = &kit.c;
    let panel = egui::Rect::from_min_size(screen.min, egui::vec2(width, screen.height()));
    let edge = egui::Rect::from_min_size(screen.min, egui::vec2(c.peek_edge, screen.height()));
    let now = ctx.input(|input| input.time);
    let pointer = ctx.pointer_hover_pos();
    let until = ctx.data(|data| data.get_temp::<f64>(peek_id()));
    let over_edge = pointer.is_some_and(|at| edge.contains(at));
    let blocked = peek_id().with("drag");
    if resized || (until.is_none() && over_edge && ctx.input(|input| input.pointer.any_down())) {
        ctx.data_mut(|data| {
            data.remove_temp::<f64>(peek_id());
            data.insert_temp(blocked, true);
        });
        return false;
    }
    if !over_edge {
        ctx.data_mut(|data| data.remove_temp::<bool>(blocked));
    } else if ctx.data(|data| data.get_temp::<bool>(blocked)).unwrap_or(false) {
        return false;
    }
    let over_panel = pointer.is_some_and(|at| panel.contains(at));
    let open = over_edge || until.is_some_and(|until| over_panel || now < until);
    if !open {
        ctx.data_mut(|data| data.remove_temp::<f64>(peek_id()));
        return false;
    }
    let close = std::time::Duration::from_millis(u64::from(c.peek_close_ms));
    if over_edge || over_panel {
        ctx.data_mut(|data| data.insert_temp(peek_id(), now + close.as_secs_f64()));
    }
    ctx.request_repaint_after(close);
    true
}

fn library_folder(app: &App) -> Option<&std::path::Path> {
    match app.library().state() {
        Listing::NoFolder => None,
        Listing::Reading { folder, .. } | Listing::Listed { folder, .. } | Listing::Failed { folder, .. } => Some(folder),
    }
}

pub(crate) fn campaign_name(app: &App, slot: &app_state::session::Slot) -> String {
    let name = slot.path().and_then(|path| path.file_stem()).map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    match slot.state() {
        Campaign::Open { recording, .. } => app.notes().value().of(&recording.id).and_then(|notes| notes.name.clone()).unwrap_or(name),
        _ => name,
    }
}

fn find_campaigns<'a>(app: &'a App, search: &str, archive: bool) -> (app_state::library::Found, Vec<(&'a app_state::library::Entry, String)>) {
    let names: Vec<_> = app.campaigns().roles().map(|(role, slot)| (role, campaign_name(app, slot), slot.path().map(std::path::PathBuf::as_path))).collect();
    let open: Vec<_> = names.iter().map(|(role, name, path)| (*role, name.as_str(), *path)).collect();
    let show_all = archive || app.campaigns().shown().is_none();
    let entries: Vec<_> = app.library().entries().iter().filter(|entry| show_all || app.notes().value().pinned(&entry.id, &entry.path)).collect();
    let labels = entry_labels(&entries, library_folder(app));
    let library: Vec<_> = labels.iter().map(String::as_str).zip(entries.iter().map(|entry| entry.path.as_path())).collect();
    let found = app_state::library::find(search, &open, &library, app.library().read_once());
    (found, entries.into_iter().zip(labels).collect())
}

pub(crate) fn search_field(ui: &mut egui::Ui, kit: &Kit, rect: egui::Rect, search: &mut String, shortcut: Option<app_state::keys::Chord>) -> (bool, egui::Id) {
    let c = &kit.c;
    let id = search_id();
    let focused = ui.memory(|memory| memory.has_focus(id));
    if focused && !search.is_empty() && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        search.clear();
    }
    let caps = chrome_controls::metrics::keycap(c, chrome_controls::Density::Menu);
    let parts = shortcut.map(app_state::keys::Chord::parts).unwrap_or_default();
    let kbd = if search.is_empty() && !focused && !parts.is_empty() {
        chrome_controls::keycap::paint(ui, c, &kit.tokens, chrome_controls::Density::Menu, rect.right(), rect.center().y, &parts)
    } else {
        from_right(rect.right(), rect.center().y, egui::Vec2::splat(caps.height))
    };
    let mut cleared = false;
    if !search.is_empty() {
        let clear = ui.interact(kbd, id.with("clear"), egui::Sense::click());
        clear.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, CLEAR_SEARCH));
        crate::icons::paint(ui.painter(), egui::Rect::from_center_size(kbd.center(), egui::Vec2::splat(c.nav_action_glyph_size)), crate::icons::Icon::Close, kit.ink(if clear.hovered() { c.row_ink } else { c.quiet_ink }));
        if clear.has_focus() {
            focus_inset(ui, kit, kbd, kit.radius(c.chip_radius));
        }
        if clear.clicked() {
            search.clear();
            cleared = true;
        }
        let _ = kit_ui::on_hover_tooltip(clear, kit, CLEAR_SEARCH, true);
    }
    let holds_query = !search.is_empty();
    let field_rect = egui::Rect::from_min_max(rect.min, egui::pos2(kbd.left() - kit.space(SpaceRole::Xs), rect.bottom()));
    let hint = search_hint(field_rect.width(), |text| ui.ctx().fonts_mut(|fonts| fonts.layout_no_wrap(text.to_owned(), kit.font(c.nav_font), egui::Color32::PLACEHOLDER).size().x));
    let field = ui.put(
        field_rect,
        egui::TextEdit::singleline(search)
            .id(id)
            .event_filter(egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: holds_query, ..egui::EventFilter::default() })
            .frame(egui::Frame::NONE)
            .hint_text(kit.text(hint, c.nav_font, c.quiet_ink))
            .font(kit.font(c.nav_font))
            .text_color(kit.ink(c.row_ink))
            .vertical_align(Align::Center)
            .desired_width(field_rect.width()),
    );
    field.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, SEARCH));
    if cleared {
        field.request_focus();
    }
    (field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)), field.id)
}

pub(crate) fn search_slot(ui: &mut egui::Ui, kit: &Kit, rect: egui::Rect, app: &App, search: &mut String, sole: Option<&app_state::library::Sole>, acts: &mut Vec<Act>) {
    if ui.data_mut(|data| data.remove_temp::<bool>(archive_id().with("focus"))).unwrap_or(false) {
        ui.memory_mut(|memory| memory.request_focus(search_id()));
    }
    let previous = search.clone();
    let (entered, field) = search_field(ui, kit, rect, search, app.keymap().first(app_state::keys::Action::Search));
    if search.trim().is_empty() {
        return;
    }
    let sole = if *search == previous { sole.cloned() } else { find_campaigns(app, search, true).0.sole };
    let Some(sole) = sole else { return };
    ui.ctx().accesskit_node_builder(field, |node| {
        node.set_description(sole.spoken());
        node.set_keyboard_shortcut("Enter");
    });
    if entered {
        acts.push(Act::app(match sole.enter {
            app_state::library::Enter::Show(role) => AppEvent::Show(role),
            app_state::library::Enter::Open(path) => AppEvent::Open(path),
        }));
        search.clear();
        dismiss_archive(ui.ctx());
    }
}

pub fn shown_campaign(name: &str) -> String {
    format!("{name}, shown campaign")
}

pub fn show_campaign(name: &str) -> String {
    format!("Show {name}")
}

fn entry_labels(entries: &[&app_state::library::Entry], root: Option<&std::path::Path>) -> Vec<String> {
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

pub fn mods_label(count: usize) -> String {
    match count {
        0 => NO_MODS.to_owned(),
        1 => format!("1 {ONE_MOD}"),
        _ => format!("{count} {MODS_COUNT}"),
    }
}

fn country_art(header: Option<&HeaderShown>, tag: &str) -> Option<widget_core::art::Art> {
    let country = header?.list.iter().find(|country| country.tag == tag)?;
    country.art.as_ref().map(|art| widget_core::art::Art::new(Arc::clone(art), country.tag.as_str()))
}

fn shown_flag(app: &App, header: Option<&HeaderShown>, recording: Option<&app_state::session::RecordingId>) -> Option<widget_core::art::Art> {
    match recording.and_then(|recording| app.edits().flag(recording)) {
        Some(tag) => country_art(header, tag),
        None => header.and_then(|header| header.chosen.as_ref()).and_then(|country| country.art.as_ref().map(|art| widget_core::art::Art::new(Arc::clone(art), country.tag.as_str()))),
    }
}

fn library_lines(ctx: &egui::Context, shown: &Shown<'_>, search: &str, archive: bool) -> (Arc<[crate::frame::LibLine]>, Option<app_state::library::Sole>) {
    use crate::frame::{Enter, Lead, LibLine, Row};
    let app = shown.app;
    let mut lines = Vec::new();
    match app.edits().task() {
        app_state::library::Task::Failed { job, why } => {
            status_lines(&mut lines, &chrome_controls::status::failure(job.failed(), TRY_AGAIN, why), Enter::EditsRetry);
            lines.push(LibLine::Action(DISMISS.to_owned(), Enter::EditsDismiss));
        }
        app_state::library::Task::Warned { why } => {
            lines.push(LibLine::Note(FINISHED_WITH_WARNING.to_owned(), None));
            lines.push(details_line(FINISHED_WITH_WARNING, why));
            lines.push(LibLine::Action(DISMISS.to_owned(), Enter::EditsDismiss));
        }
        app_state::library::Task::Idle | app_state::library::Task::Running { .. } => {}
    }
    let (found, candidates) = find_campaigns(app, search, archive);
    let renaming = crate::library_controls::renaming_path(ctx);
    let shown_role = app.campaigns().shown_role();
    for (role, slot) in found.open.iter().filter_map(|role| app.campaigns().slot(*role).map(|slot| (*role, slot))) {
        let name = slot.path().and_then(|path| path.file_stem()).map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let upgrade = shown.upgrades.get(&role).copied();
        let label = match slot.state() {
            Campaign::Opening { .. } if upgrade.is_none() => format!("{name} · opening…"),
            _ => campaign_name(app, slot),
        };
        let current = shown_role == Some(role);
        let recording = match slot.state() {
            Campaign::Open { recording, .. } => Some(recording.id.clone()),
            _ => slot.path().and_then(|path| app.library().entries().iter().find(|entry| entry.path == *path)).map(|entry| entry.id.clone()),
        };
        let failed = match slot.state() {
            Campaign::Failed { why, gone, .. } => Some((why.as_str(), crate::library_controls::Failure::of(app, why, *gone))),
            _ => None,
        };
        let edit = slot.path().map(|path| crate::library_controls::Row {
            path: path.clone(),
            name: name.clone(),
            recording: recording.clone().filter(|recording| !recording.0.is_empty()),
            role: Some(role),
            failed: failed.map(|(_, failure)| failure),
            opening: matches!(slot.state(), Campaign::Opening { .. }),
            open: matches!(slot.state(), Campaign::Open { .. }),
            shown: current,
            flagged: recording.as_ref().and_then(|recording| app.edits().flag(recording)).is_some(),
            pinned: recording.as_ref()
                .filter(|id| !id.0.is_empty() && app.library().entries().iter().any(|entry| entry.path == *path && entry.id == **id))
                .map(|id| app.notes().value().pinned(id, path)),
        });
        let flag = if current { shown_flag(app, shown.header, recording.as_ref()) } else { recording.as_ref().and_then(|recording| app.edits().flag(recording)).and_then(|tag| country_art(shown.header, tag)) };
        let lead = match (failed, flag) {
            (Some(_), _) => Lead::Icon(crate::icons::Icon::Alert),
            (None, Some(flag)) => Lead::Flag(flag),
            (None, None) => Lead::Icon(crate::icons::Icon::Flag),
        };
        lines.push(LibLine::Row(Box::new(Row {
            lead,
            spoken: if current { shown_campaign(&label) } else { show_campaign(&label) },
            title: label,
            upgrade,
            hover: slot.path().map(|path| path.display().to_string()),
            current,
            enter: crate::frame::Enter::Show(role),
            close: Some((role, format!("Close {name}"))),
            renaming: slot.path().is_some_and(|path| renaming.as_ref() == Some(path)),
            edit,
        })));
        if let Some((why, failure)) = failed {
            status_lines(&mut lines, &open_failure(why, failure), Enter::Recover(role, failure));
        }
    }
    let opened = lines.iter().any(|line| matches!(line, LibLine::Row(_)));
    let library = app.library();
    let (entries, problem, folder) = match library.state() {
        Listing::NoFolder => (&[][..], Some((NO_LIBRARY.to_owned(), Some((CHOOSE_FOLDER, Enter::PickFolder)))), None),
        Listing::Reading { entries, folder, .. } if entries.is_empty() => (&[][..], Some((SCANNING.to_owned(), None)), Some(folder)),
        Listing::Reading { entries, folder, .. } | Listing::Listed { entries, folder } => (entries.as_slice(), None, Some(folder)),
        Listing::Failed { entries, folder, .. } => (entries.as_slice(), None, Some(folder)),
    };
    let troubled = problem.is_some() || matches!(library.state(), Listing::Failed { .. });
    if let Some((text, action)) = problem {
        lines.push(LibLine::Note(text, None));
        if let Some((label, enter)) = action {
            lines.push(LibLine::Action(label.to_owned(), enter));
        }
    }
    if let Listing::Failed { why, .. } = library.state() {
        status_lines(&mut lines, &chrome_controls::status::failure(LIBRARY_UNREADABLE, TRY_AGAIN, why), Enter::Retry);
        lines.push(LibLine::Action(CHOOSE_FOLDER.to_owned(), Enter::PickFolder));
    }
    let matching = found.library.iter().filter_map(|at| candidates.get(*at));
    if !troubled {
        if found.searching && found.open.is_empty() && found.library.is_empty() {
            lines.push(LibLine::Note(NO_MATCHING_RECORDINGS.to_owned(), None));
        } else if archive && !opened && entries.is_empty() && library.unread().is_empty() {
            lines.push(LibLine::Note(EMPTY_FOLDER.to_owned(), folder.map(|folder| saved_in(folder))));
        }
    }
    let unread = library.unread();
    if !unread.is_empty() {
        let title = unreadable_count(unread.len());
        let technical: Vec<String> = unread.iter().map(|entry| {
            let name = entry.path.file_name().map_or_else(|| entry.name.clone(), |name| name.to_string_lossy().into_owned());
            format!("{name}: {}", entry.unread.as_deref().unwrap_or_default())
        }).collect();
        lines.push(LibLine::Note(title.clone(), None));
        lines.push(LibLine::Action(READ_AGAIN.to_owned(), Enter::Refresh));
        lines.push(details_line(&title, &technical.join("\n")));
    }
    for (entry, label) in matching {
        let flag = app.edits().flag(&entry.id).and_then(|tag| country_art(shown.header, tag));
        lines.push(LibLine::Row(Box::new(Row {
            lead: flag.map_or(Lead::Icon(crate::icons::Icon::File), Lead::Flag),
            title: label.clone(),
            spoken: label.clone(),
            upgrade: None,
            hover: Some(entry.path.display().to_string()),
            current: false,
            enter: Enter::Open(entry.path.clone()),
            close: None,
            renaming: renaming.as_ref() == Some(&entry.path),
            edit: Some(crate::library_controls::Row {
                path: entry.path.clone(),
                name: entry.path.file_stem().map_or_else(|| entry.name.clone(), |stem| stem.to_string_lossy().into_owned()),
                recording: Some(entry.id.clone()).filter(|recording| !recording.0.is_empty()),
                role: None,
                failed: None,
                opening: false,
                open: false,
                shown: false,
                flagged: app.edits().flag(&entry.id).is_some(),
                pinned: (!entry.id.0.is_empty()).then(|| app.notes().value().pinned(&entry.id, &entry.path)),
            }),
        })));
    }
    (lines.into(), found.sole)
}

fn export_chip(app: &App) -> Option<crate::frame::ExportChip> {
    if !app.export().behind() {
        return None;
    }
    let (title, progress) = match app.export().state() {
        app_state::export::Exporting::Running { progress, .. } => (crate::export::dialog::chip_text(progress), crate::export::dialog::fraction(progress)),
        app_state::export::Exporting::Saving { .. } => (crate::export::dialog::EXPORTING.to_owned(), None),
        _ => return None,
    };
    Some(crate::frame::ExportChip { spoken: format!("{title} · {}", crate::frame::input::SHOW_EXPORT), title, progress })
}

fn history_shown(app: &App) -> Option<String> {
    let (recording, branch) = app.campaigns().shown()?;
    let notes = branch.joins.iter().any(|join| matches!(join.evidence, Evidence::Unconfirmed | Evidence::Unrecorded | Evidence::Chosen));
    if recording.branches.len() <= 1 && !notes {
        return None;
    }
    history_labels(&recording.branches).get(&branch.id).cloned()
}

fn timeline_key(role: Role, branch: u64) -> u64 {
    scene_marks::Key::of(("timeline", role.0, branch)).0
}

pub fn loaded_a_save(hour: i32) -> String {
    format!("{} · {}", widget_core::date::format_day(hour), crate::components::calendar::LOADED_A_SAVE)
}

fn frame_timeline(shown: &Shown<'_>, motion: &crate::frame::motion::Motion) -> Option<crate::frame::Timeline> {
    timeline_of(shown.app, |position| motion.drawn(position), motion.edit.value())
}

fn timeline_of(app: &App, drawn: impl Fn(f64) -> f64, dim: f32) -> Option<crate::frame::Timeline> {
    let role = app.campaigns().shown_role()?;
    let (_, branch) = app.campaigns().shown()?;
    let extent = app.playback().extent()?;
    let sample = app.sample();
    let (first, last) = (f64::from(extent.first), f64::from(extent.last));
    let half = f64::midpoint(1.0, 0.0);
    let position = sample.map_or(first, |sample| sample.position).clamp(first, last);
    Some(crate::frame::Timeline {
        extent: crate::frame::line::Extent { first, last },
        position,
        drawn: drawn(position).clamp(first, last),
        gaps: branch.gaps.iter().map(|gap| ((f64::from(gap.first) - half).max(first), (f64::from(gap.last) + half).min(last))).collect(),
        loads: branch.fork.into_iter().chain(branch.joins.iter().map(|join| join.at)).map(|hour| (f64::from(hour), loaded_a_save(hour))).collect(),
        enabled: sample.is_some() && last > first,
        playing: sample.is_some_and(|sample| sample.playing),
        dim,
        key: timeline_key(role, branch.id),
    })
}

fn frame_tools(shown: &Shown<'_>) -> Option<crate::frame::Tools> {
    use app_state::map::{MapSurface, Window};
    let app = shown.app;
    if app.page() != Location::Map || app.campaigns().shown().is_none() {
        return None;
    }
    let place = app.map_place();
    let controlled = matches!(place, Some(MapSurface::Page | MapSurface::PopOut));
    let failed = matches!(app.map().state(), app_state::map::MapView::Failed { .. });
    let (restart, popout) = match app.popout().state() {
        _ if !controlled || shown.map.is_none() => (false, None),
        Window::Open { .. } => (failed && place == Some(MapSurface::PopOut), Some(true)),
        Window::Opening { .. } => (false, Some(true)),
        Window::Closed | Window::Failed { .. } if place == Some(MapSurface::Page) => (false, Some(false)),
        Window::Closed | Window::Failed { .. } => (false, None),
    };
    let ready = match shown.map.filter(|_| controlled) {
        Some(app_state::map::MapView::Ready { camera, .. }) => Some(camera),
        _ => None,
    };
    let camera = ready.map(|camera| (crate::map_controls::MODES.iter().position(|option| option.mode == camera.mode).unwrap_or_default(), camera.mode != app_state::map::CameraMode::Map));
    let full_screen = ready.is_some() && place == Some(MapSurface::Page);
    Some(crate::frame::Tools { restart, popout, full_screen, camera, overlays: ready.is_some_and(|camera| camera.overlays), export: ready.is_some(), muted: Some(app.settings().value().map.muted), pane_cut: shown.map_pane_cut.clone().filter(|_| full_screen) })
}

fn aircraft_chip(shown: &Shown<'_>) -> Option<crate::frame::AircraftChip> {
    let view = shown.aircraft.as_ref()?;
    match shown.map {
        Some(app_state::map::MapView::Ready { camera, .. }) if shown.app.page() == Location::Map && camera.mode == app_state::map::CameraMode::Fly => Some(crate::details::aircraft::chip(camera, view)),
        _ => None,
    }
}

pub(crate) struct FrameInputs<'a> {
    pub float: crate::frame::Float,
    pub width: f32,
    pub range: (f32, f32),
    pub search: &'a str,
    pub narrow: bool,
    pub motion: &'a crate::frame::motion::Motion,
}

fn place_names(app: &App) -> Option<(String, String)> {
    match app.location() {
        Location::Analytics => {
            let document = app.pages().document();
            document.pages.iter().find(|page| page.id == document.shown).map(|page| (ANALYTICS.to_owned(), app.pages().label(page).to_owned()))
        }
        Location::Map => Some((String::new(), CAMPAIGN_MAP.to_owned())),
        Location::Settings(section) => Some((SETTINGS.to_owned(), crate::settings_page::section_label(section).to_owned())),
    }
}

fn current_page(app: &App) -> Option<usize> {
    let document = app.pages().document();
    (app.page() == Location::Analytics && app.campaigns().shown().is_some()).then(|| document.pages.iter().position(|page| page.id == document.shown)).flatten()
}

pub(crate) fn shell_model(ctx: &egui::Context, kit: &Kit, shown: &Shown<'_>, screen: egui::Rect, (frame, search): (&mut crate::frame::Frame, &str), dt: f32) -> crate::frame::Model {
    use crate::frame::Float;
    let c = &kit.c;
    let app = shown.app;
    let sidebar = app.settings().value().sidebar;
    let narrow = screen.width() < c.shell_narrow_below;
    let dragged = crate::frame::input::dragged_width(ctx);
    let factor = app.settings().value().typography.factor();
    let room = if narrow { screen.width() } else { screen.width() - c.min_content_width };
    let width = sidebar_width(sidebar.width, dragged, factor, room);
    let over = (narrow || !sidebar.shown) && crate::frame::input::sidebar_over(ctx);
    let resized = frame.laid.as_ref().is_some_and(|laid| laid.size != (screen.width(), screen.height()));
    let peek = !over && !narrow && !sidebar.shown && peeking(ctx, kit, screen, sidebar_width(sidebar.width, dragged, factor, screen.width()), resized);
    let sample = app.sample();
    let goals = crate::frame::motion::Goals {
        side: if !narrow && sidebar.shown { 1.0 } else { 0.0 },
        over: if over { 1.0 } else { 0.0 },
        page: current_page(app),
        playing: sample.is_some_and(|sample| sample.playing),
        speed: app.playback().speed().label(),
        position: sample.map(|sample| sample.position),
        follow: sample.is_some_and(|sample| sample.playing) || frame.look.scrubbing,
        editing: crate::arrange::editing(app).is_some(),
        level: f32::from(app.speed_scale().level_of(app.chosen_speed()).unwrap_or(0)),
        surface: u8::from(app.speed_surface() == app_state::speeds::Surface::Map),
        actions: page_actions(app),
        expanded: app.expanded().filter(|_| app.page() == Location::Analytics),
        return_delay: std::time::Duration::from_millis(u64::from(c.widget_return_delay_ms)).as_secs_f32(),
    };
    frame.motion.frame(&goals, &kit.tokens.motion, kit.reduced, dt);
    let float = if over || frame.motion.over.value() > 0.0 {
        Float::Over
    } else if peek {
        Float::Peek
    } else if narrow {
        Float::Over
    } else {
        Float::Docked
    };
    let model = frame_model(ctx, shown, &FrameInputs { float, width, range: sidebar_widths(factor), search, narrow, motion: &frame.motion });
    let query = model.side.as_ref().filter(|side| side.archive).map(|_| search);
    if frame.library_query.as_deref() != query {
        frame.library_query = query.map(str::to_owned);
        frame.scroll.library = 0.0;
        frame.scroll.library_target = 0.0;
        frame.scroll.library_started = false;
    }
    model
}

fn page_actions(app: &app_state::app::App) -> crate::frame::PageActions {
    use crate::frame::PageActions;
    match (app.page() == Location::Analytics && app.campaigns().shown().is_some(), crate::arrange::editing(app)) {
        (false, _) => PageActions::None,
        (true, None) => PageActions::View,
        (true, Some((draft, _))) => {
            let pages = app.pages();
            PageActions::Arranging { reset: draft != pages.catalogue().defaults(pages.shown()).as_slice(), dirty: pages.dirty(pages.shown()) }
        }
    }
}

fn frame_model(ctx: &egui::Context, shown: &Shown<'_>, inputs: &FrameInputs<'_>) -> crate::frame::Model {
    use crate::frame::{Bar, CampaignChip, Float, Model, PageRow, Side, Transport};
    let app = shown.app;
    let settings = app.settings().value();
    let location = app.page();
    let open = app.campaigns().shown().is_some();
    let campaign = app.campaigns().shown_role().and_then(|role| app.campaigns().slot(role)).filter(|_| open).map(|slot| {
        let recording = match slot.state() {
            Campaign::Open { recording, .. } => Some(recording.id.clone()),
            _ => None,
        };
        CampaignChip { title: campaign_name(app, slot), mods: shown.recording.as_ref().map(|rec| mods_label(rec.recorded_with.mods.len())), flag: shown_flag(app, shown.header, recording.as_ref()) }
    });
    let document = app.pages().document();
    let renaming = match app.pages().task() {
        app_state::pages::PageTask::Renaming { page, .. } => Some(page),
        _ => None,
    };
    let pages = document
        .pages
        .iter()
        .map(|page| PageRow {
            id: page.id.clone(),
            icon: crate::icon_style::drawn(&crate::icon_style::Target::Sidebar(crate::icon_style::page(&page.id)).style(settings), crate::catalogue::page_icon(&page.id)),
            label: app.pages().label(page).to_owned(),
            count: page.layouts.iter().find(|layout| layout.id == page.current).map_or(0, |layout| layout.placements.len()),
            unsaved: unsaved_page(app, page),
            current: location == Location::Analytics && document.shown == page.id,
            renaming: renaming == Some(&page.id),
        })
        .collect();
    let motion = inputs.motion;
    let shown_by = match inputs.float {
        Float::Docked => motion.side.value(),
        Float::Over => motion.over.value(),
        Float::Peek => 1.0,
    };
    let archive = ctx.data(|data| data.get_temp::<bool>(archive_id())).unwrap_or_default();
    let side = (shown_by > 0.0).then(|| {
        let (library, sole) = library_lines(ctx, shown, if archive { inputs.search } else { "" }, archive);
        Side {
            width: inputs.width,
            range: inputs.range,
            shown: shown_by,
            float: inputs.float,
            campaign: Some(campaign.unwrap_or_else(|| CampaignChip { title: "Campaign".into(), mods: None, flag: None })),
            tint_at: current_page(app).and(motion.tint.map(|tint| tint.value())),
            map_current: location == Location::Map,
            analytics_open: crate::frame::input::analytics_open(ctx),
            pages,
            archive,
            library,
            sole,
            settings_current: matches!(app.location(), Location::Settings(_)),
            icons: crate::frame::SideIcons {
                map: crate::icon_style::drawn(&crate::icon_style::Target::Sidebar(crate::icon_style::MAP.into()).style(settings), crate::icons::Icon::Map),
                analytics: crate::icon_style::drawn(&crate::icon_style::Target::Sidebar(crate::icon_style::ANALYTICS.into()).style(settings), crate::icons::Icon::Grid),
                library: crate::icon_style::drawn(&crate::icon_style::Target::Sidebar(crate::icon_style::LIBRARY.into()).style(settings), if archive { crate::icons::Icon::FolderOpen } else { crate::icons::Icon::Folder }),
            },
        }
    });
    let breadcrumb = side.as_ref().is_none_or(Side::floating).then(|| place_names(app)).flatten();
    let sample = app.sample();
    let transport = if open {
        let (first, last) = app.playback().extent().map_or((0, 0), |extent| (extent.first, extent.last));
        let hour = sample.map_or(first, |sample| sample.hour());
        let playing = sample.is_some_and(|sample| sample.playing);
        Transport {
            playing,
            can_play: sample.is_some() && (playing || hour < last),
            open: sample.is_some(),
            speed: app.playback().speed().label(),
            speed_name: app.speed_surface().speed_name(),
            speed_open: kit_ui::popover_is_open(ctx, crate::frame::input::speed_id()),
            paused_by: motion.play.value(),
            speed_was: motion.speed.as_ref().map(|(was, fade)| (was.clone(), fade.value())),
            steps: speed_steps(app, motion.level.value()),
        }
    } else {
        Transport {
            playing: false,
            can_play: false,
            open: false,
            speed: "Speed".into(),
            speed_name: crate::frame::input::SPEED,
            speed_open: false,
            paused_by: 0.0,
            speed_was: None,
            steps: Default::default(),
        }
    };
    let bar = Bar {
        sidebar_shown: settings.sidebar.shown,
        breadcrumb,
        country: if open {
            shown.header.map(|header| country_chip(header, kit_ui::popover_is_open(ctx, header_country_popover_id(header.role))))
        } else {
            Some(crate::frame::CountryChip { title: "Country".into(), note: None, flag: None, spoken: "Country".into(), open: false })
        },
        history: if open { history_shown(app) } else { Some("History".into()) },
        transport: Some(transport),
        page_actions: page_actions(app),
        aircraft: aircraft_chip(shown),
        note: shown.page_note.clone().filter(|_| open),
        exporting: export_chip(app),
        agent: shown.agent.map(str::to_owned),
        tools: frame_tools(shown),
        notices: {
            let lines = notice_lines(app);
            lines.first().map(|line| (line.tone, lines.len()))
        },
        actions_shown: if crate::arrange::editing(app).is_some() { motion.edit.value() } else { 1.0 - motion.edit.value() },
        actions_was: motion.actions_was,
    };
    Model {
        location,
        side,
        narrow: inputs.narrow,
        bar,
        timeline: frame_timeline(shown, motion),
        maximised: shown.maximised,
        full_screen: shown.full_screen,
        brand: shown.brand,
    }
}

pub(crate) fn history_popover(ctx: &egui::Context, kit: &Kit, app: &App, id: egui::Id, anchor: kit_ui::AnchorRect, acts: &mut Vec<Act>) {
    let (Some(role), Some((recording, branch))) = (app.campaigns().shown_role(), app.campaigns().shown()) else {
        kit_ui::popover_close(ctx, id, false);
        return;
    };
    let c = &kit.c;
    let labels = history_labels(&recording.branches);
    let notes: Vec<&Join> = branch.joins.iter().filter(|join| matches!(join.evidence, Evidence::Unconfirmed | Evidence::Unrecorded | Evidence::Chosen)).collect();
    let first = recording.branches.iter().map(|other| other.extent.first).min().unwrap_or(branch.extent.first);
    let last = recording.branches.iter().map(|other| other.extent.last).max().unwrap_or(branch.extent.last);
    let config = kit_ui::PopoverConfig::new(id, anchor, HISTORY).align(kit_ui::PopoverAlign::Start).padding(egui::Vec2::splat(c.widget_menu_pad)).opener(kit_ui::popover_opener(ctx, id));
    let branch_ids: Vec<egui::Id> = recording.branches.iter().map(|other| id.with(("branch", other.id))).collect();
    let fork = branch.fork.filter(|hour| (branch.extent.first..=branch.extent.last).contains(hour));
    let jump = id.with("jump to divergence");
    let mut choice_ids: Vec<egui::Id> = notes
        .iter()
        .enumerate()
        .filter(|(_, join)| join.choices.len() > 1 || join.evidence == Evidence::Chosen)
        .flat_map(|(at, join)| (0..join.choices.len()).map(move |k| id.with(("join", at, k))).chain((join.evidence == Evidence::Chosen).then(|| id.with(("as recorded", at)))))
        .collect();
    if fork.is_some() {
        choice_ids.insert(0, jump);
    }
    let out = crate::menu::popover(ctx, kit, config, |m| {
        use crate::menu::build::{column, fixed, grow, pad, row};
        let c = m.kit.c;
        let track_width = c.history_track_width;
        let list = id.with("branches");
        let lines = (c.history_row_height, c.history_row_height * c.picker_shown_rows_count as f32);
        if m.scope.just_opened
            && let Some(at) = recording.branches.iter().position(|other| other.id == branch.id)
        {
            crate::menu::build::set_offset(ctx, list, (at as f32 * lines.0 - f32::midpoint(lines.1 - lines.0, 0.0)).max(0.0));
        }
        history_keys(ctx, list, &branch_ids, &choice_ids, lines);
        m.boxed(taffy::Style { padding: pad(m.kit.menu.pad_x, m.kit.menu.pad_y), ..column(c.menu_item_gap) }, |m| m.group(HISTORY));
        m.list(list, recording.branches.len(), lines.0, lines.1, |m, at| {
            let other = &recording.branches[at];
            let current = other.id == branch.id;
            let name = labels.get(&other.id).cloned().unwrap_or_default();
            let span = history_span(other, app.history_destination(other));
            let style = taffy::Style { size: taffy::Size { width: taffy::prelude::auto(), height: taffy::prelude::length(c.history_row_height) }, padding: pad(m.kit.menu.pad_x, 0.0), ..row(m.kit.menu.gap) };
            let state = crate::menu::build::RowState { selected: current, check: true, ..Default::default() };
            let (response, ()) = m.menu_row(branch_ids[at], &state, style, |m, _| {
                m.boxed(grow(column(0.0)), |m| {
                    m.label(&name, TypeRole::BodyStrong, c.row_ink, false);
                    m.text(&span, TypeRole::Label, c.quiet_ink);
                });
                m.boxed(fixed(track_width, c.history_row_height), |m| history_track(m, other, (first, last)));
            });
            response.widget_info(|| {
                let mut info = egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name.as_str());
                info.selected = Some(current);
                info
            });
            ctx.accesskit_node_builder(response.id, |node| node.set_description(span.as_str()));
            if current {
                m.scope.autofocus(&response);
            }
            if response.clicked() {
                if !current {
                    acts.push(Act::app(AppEvent::Campaign(role, CampaignEvent::ChooseBranch(other.id))));
                }
                m.scope.close();
            }
        });
        history_years(m, track_width, (first, last));
        if let Some(hour) = fork
            && m.item_as(jump, &kit_ui::MenuItem::new("Jump To Divergence")).clicked()
        {
            acts.push(Act::app(AppEvent::Playback(app_state::playback::PlaybackEvent::Seek(hour))));
            m.scope.close();
        }
        for (at, join) in notes.iter().enumerate() {
            m.boxed(taffy::Style { padding: pad(m.kit.menu.pad_x, m.kit.menu.pad_y), ..column(c.menu_item_gap) }, |m| {
                m.wrapped(&join_note(join), TypeRole::Body, c.quiet_ink);
                if join.choices.len() > 1 || join.evidence == Evidence::Chosen {
                    m.wrapped(GOES_ON_FROM, TypeRole::Body, c.quiet_ink);
                }
            });
            if join.choices.len() <= 1 && join.evidence != Evidence::Chosen {
                continue;
            }
            for (k, choice) in join.choices.iter().enumerate() {
                let response = m.choice(id.with(("join", at, k)), &choice_row(choice.extent.first, choice.extent.last), join.parent == choice.segment);
                if response.clicked() {
                    acts.push(Act::app(AppEvent::ChooseJoin { role, segment: join.segment.clone(), parent: Some(choice.segment.clone()) }));
                    m.scope.close();
                }
            }
            if join.evidence == Evidence::Chosen {
                let response = m.choice(id.with(("as recorded", at)), AS_RECORDED, false);
                if response.clicked() {
                    acts.push(Act::app(AppEvent::ChooseJoin { role, segment: join.segment.clone(), parent: None }));
                    m.scope.close();
                }
            }
        }
    });
    if out.closed {
        kit_ui::popover_close(ctx, id, false);
    }
}

fn history_keys(ctx: &egui::Context, list: egui::Id, branches: &[egui::Id], choices: &[egui::Id], (row_height, view): (f32, f32)) {
    use crate::components::picker::{move_index, reveal_scroll};
    let walked: Vec<egui::Id> = branches.iter().chain(choices).copied().collect();
    let focused = ctx.memory(|memory| memory.focused());
    let current = focused.and_then(|held| walked.iter().position(|id| *id == held));
    if let Some(at) = current {
        ctx.memory_mut(|memory| memory.set_focus_lock_filter(walked[at], egui::EventFilter { vertical_arrows: true, ..Default::default() }));
    }
    let page = (view / row_height).floor().max(1.0) as usize;
    let key = ctx.input(|input| [egui::Key::ArrowDown, egui::Key::ArrowUp, egui::Key::Home, egui::Key::End, egui::Key::PageDown, egui::Key::PageUp].into_iter().find(|&key| input.key_pressed(key)));
    let Some(next) = key.and_then(|key| move_index(key, current, walked.len(), page)) else { return };
    if next < branches.len() {
        crate::menu::build::set_offset(ctx, list, reveal_scroll(next, crate::menu::build::offset_of(ctx, list), view, row_height));
    }
    ctx.memory_mut(|memory| memory.request_focus(walked[next]));
}

fn history_span(branch: &Branch, destination: Option<i32>) -> String {
    use widget_core::date::format_day;
    let extent = branch.extent;
    match destination {
        Some(hour) => format!("{} – {}  →  {}", format_day(extent.first), format_day(extent.last), format_day(hour)),
        None => format!("{} to {}", format_date_time(extent.first), format_date_time(extent.last)),
    }
}

fn history_track(m: &mut crate::menu::Menu<'_>, branch: &Branch, (first, last): (i32, i32)) {
    let c = m.kit.c;
    let span = f64::from((last - first).max(1));
    let x = |hour: i32| (f64::from(hour - first) / span) as f32;
    let fork = branch.fork.unwrap_or(branch.extent.first);
    let start = if branch.main { branch.extent.first } else { fork };
    if !branch.main && fork > first {
        m.span(x(first), x(fork), c.history_track_thin, c.history_shared_band, true);
    }
    m.span(x(start), x(branch.extent.last), c.history_track_thick, if branch.main { c.history_main_band } else { c.history_own_band }, true);
    if let Some(fork) = branch.fork.filter(|_| !branch.main) {
        let dot = c.line_load_dot_size / c.history_track_width;
        let reach = f32::midpoint(dot, 0.0);
        m.span(x(fork) - reach, x(fork) + reach, c.line_load_dot_size, c.history_fork_band, true);
    }
}

fn history_years(m: &mut crate::menu::Menu<'_>, track_width: f32, (first, last): (i32, i32)) {
    use crate::menu::build::{pad, row, sq};
    let (Some(a), Some(z)) = (game_date(first), game_date(last)) else { return };
    if a.year == z.year {
        return;
    }
    let c = m.kit.c;
    let span = f64::from((last - first).max(1));
    let track = taffy::Style { size: sq(track_width, c.history_years_height), ..row(0.0) };
    m.boxed(taffy::Style { padding: pad(m.kit.menu.pad_x, 0.0), ..row(m.kit.menu.gap) }, |m| {
        m.filler();
        m.boxed(track, |m| {
            let mut right_edge = 0.0;
            for year in a.year + 1..=z.year {
                let Some(hour) = widget_core::date::first_hour_of_month(year, 1) else { continue };
                let x = (f64::from(hour - first) / span) as f32 * track_width;
                let text = year.to_string();
                let width = m.width(&text, TypeRole::Label);
                let left = (x - f32::midpoint(width, 0.0)).clamp(0.0, (track_width - width).max(0.0));
                if right_edge > 0.0 && left < right_edge + m.kit.menu.gap {
                    continue;
                }
                m.space_x(left - right_edge);
                m.text(&text, TypeRole::Label, c.quiet_ink);
                right_edge = left + width;
            }
        });
        m.space_x(m.kit.menu.icon);
    });
}

pub const NOT_AT_THIS_DATE: &str = "Not at this date";
pub const MUTE: &str = "Mute Map Audio";
pub const UNMUTE: &str = "Unmute Map Audio";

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
            Notice::Analytics { detail } => (ANALYTICS, detail.clone()),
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnheldRow {
    pub names: Vec<String>,
    pub reason: String,
}

pub fn unheld_row(group: &unheld::Group, limit: usize) -> UnheldRow {
    let names: Vec<String> = group.data.iter().map(|(data, hour)| match hour {
        Some(hour) => format!("{data} · {}", widget_core::date::format_date_time(*hour)),
        None => data.clone(),
    }).collect();
    UnheldRow { names: shown_names(&names, limit), reason: unheld_reason(group) }
}

fn unheld_reason(group: &unheld::Group) -> String {
    let one = group.data.len() == 1;
    match &group.cause {
        Some(unheld::Cause::Mod { name }) => format!("{name} changes how {} stored", if one { "this is" } else { "these are" }),
        Some(unheld::Cause::Dlc { name }) => format!("Requires {name}"),
        Some(unheld::Cause::GameBuild { version }) => format!("{GAME_VERSION_UNVERIFIED} · {version}"),
        Some(unheld::Cause::Damage) => RECORDING_DAMAGE.to_owned(),
        Some(unheld::Cause::CaptureMode) => MAP_AND_BATTLES_ONLY.to_owned(),
        Some(unheld::Cause::OlderFormat | unheld::Cause::FormatChanged) => OLDER_RECORDING.to_owned(),
        None => group.reason.trim_end_matches('.').to_owned(),
    }
}

pub fn shown_names(names: &[String], limit: usize) -> Vec<String> {
    let mut shown: Vec<String> = names.iter().take(limit).cloned().collect();
    if names.len() > limit {
        shown.push(format!("+{}", names.len() - limit));
    }
    shown
}

pub fn details_label(count: usize) -> String {
    if count == 0 { RECORDING_DETAILS.to_owned() } else { format!("{RECORDING_DETAILS} · {count}") }
}

pub struct DetailsHead<'a> {
    pub flag: Option<widget_core::art::Art>,
    pub name: &'a str,
    pub span: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WithRow {
    pub label: &'static str,
    pub value: String,
    pub hover: Option<String>,
    pub names: Option<String>,
    pub one_line: bool,
}

const RECORDED_WITH_UNKNOWN: &str = "Not recorded";

pub fn recorded_with_rows(with: &crate::io::RecordedWith, limit: usize) -> Vec<WithRow> {
    let row = |label, value: String, hover: Option<String>| WithRow { label, value, hover, names: None, one_line: false };
    let not_recorded = || RECORDED_WITH_UNKNOWN.to_owned();
    let mut rows = vec![
        row(GAME, with.game_version.clone(), None),
        row(FORMAT, with.format.map_or_else(not_recorded, |format| format.to_string()), Some("Every recording opens in every later version".to_owned())),
        row(RECORDER, with.recorder.clone().unwrap_or_else(not_recorded), Some(RECORDER_HOVER.to_owned())),
    ];
    match with.mods.as_slice() {
        [] => {}
        [only] => rows.push(WithRow { one_line: true, ..row(MODS, only.clone(), Some(only.clone())) }),
        mods => rows.push(WithRow { names: Some(shown_names(mods, limit).join(", ")), ..row(MODS, mods.len().to_string(), Some(mods.join("\n"))) }),
    }
    if !with.dlc.is_empty() {
        rows.push(row(DLC, with.dlc.len().to_string(), Some(with.dlc.join("\n"))));
    }
    rows.push(row(HISTORIES, with.histories.to_string(), None));
    rows
}

pub const GAME: &str = "Game";
pub const FORMAT: &str = "Format";
pub const RECORDER: &str = "BattlePlan Recorder";
pub const RECORDER_HOVER: &str = "The BattlePlan Recorder build that wrote this recording";
pub const DLC: &str = "DLC";
pub const HISTORIES: &str = "Histories";

pub(crate) fn recording_details_body(m: &mut crate::menu::Menu<'_>, head: &DetailsHead<'_>, notices: &[Notice], reader: Option<&RecordingMeta>) {
    use crate::menu::build::{column, grow, pad, row};
    let c = m.kit.c;
    let groups = detail_groups(notices);
    let limit = c.recording_details_names_count as usize;
    m.boxed(taffy::Style { padding: pad(m.kit.menu.pad_x, m.kit.menu.pad_y), ..row(m.kit.menu.gap) }, |m| {
        match &head.flag {
            Some(flag) => m.art(flag.clone(), c.side_campaign_flag_width, c.side_campaign_flag_height, m.kit.tokens.radius.get(scene_style::RadiusRole::Mark)),
            None => m.icon(crate::icons::Icon::Flag, m.kit.menu.icon, c.overlay_quiet_ink, false),
        }
        m.boxed(grow(column(0.0)), |m| {
            m.wrapped(head.name, TypeRole::BodyStrong, c.overlay_ink);
            if let Some(span) = &head.span {
                m.wrapped(span, TypeRole::Label, c.overlay_quiet_ink);
            }
        });
    });
    m.rule();
    if let Some(with) = reader.map(|reader| &reader.recorded_with) {
        m.caption(RECORDED_WITH);
        for shown in recorded_with_rows(with, limit) {
            let style = taffy::Style { padding: pad(m.kit.menu.pad_x, m.kit.menu.pad_y), ..column(0.0) };
            let (response, ()) = m.hit(egui::Id::new(("recorded with", shown.label)), crate::menu::Look::Bare, egui::Sense::hover(), style, |m, _| {
                m.boxed(row(m.kit.menu.gap), |m| {
                    m.text(shown.label, TypeRole::Body, c.overlay_quiet_ink);
                    m.filler();
                    m.lines(&shown.value, TypeRole::Body, c.overlay_ink, if shown.one_line { 1 } else { usize::MAX });
                });
                if let Some(names) = &shown.names {
                    m.lines(names, TypeRole::Label, c.overlay_quiet_ink, c.recording_details_names_lines_count as usize);
                }
            });
            let said = shown.hover.as_ref().filter(|_| shown.names.is_some()).map_or_else(|| shown.value.clone(), |all| all.replace('\n', ", "));
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, format!("{}: {said}", shown.label)));
            if let Some(hover) = &shown.hover {
                let _ = kit_ui::on_hover_tooltip(response, &m.kit, hover, false);
            }
        }
    }
    let style = taffy::Style { padding: pad(m.kit.menu.pad_x, m.kit.menu.pad_y), ..column(c.menu_item_gap) };
    m.boxed(style, |m| {
        for (title, lines) in &groups {
            m.wrapped(&format!("{title} · {}", lines.len()), TypeRole::BodyStrong, c.row_ink);
            for text in lines {
                m.wrapped(text, TypeRole::Body, c.quiet_ink);
            }
        }
        let unheld = reader.map(|reader| reader.unheld.as_slice()).unwrap_or_default();
        if !unheld.is_empty() {
            m.wrapped(&format!("{} · {}", widget_core::body::STATE_NOT_RECORDED, unheld.len()), TypeRole::BodyStrong, c.row_ink);
            let all_id = egui::Id::new(("recording details", "all"));
            let all = m.ctx().data(|data| data.get_temp::<bool>(all_id)).unwrap_or(false);
            let shown = if all { unheld.len() } else { unheld.len().min(limit) };
            for group in &unheld[..shown] {
                let row = unheld_row(group, limit);
                for name in &row.names {
                    m.wrapped(name, TypeRole::Body, c.row_ink);
                }
                m.wrapped(&row.reason, TypeRole::Label, c.quiet_ink);
            }
            if shown < unheld.len() && m.link(all_id, &format!("{SHOW_ALL} · {}", unheld.len())).clicked() {
                m.ctx().data_mut(|data| data.insert_temp(all_id, true));
            }
        }
    });
}

pub const SHOW_ALL: &str = "Show All";

pub(crate) struct NoticeLine {
    pub title: String,
    pub reason: Option<String>,
    pub details: Option<String>,
    pub tone: Severity,
    pub action: Option<(&'static str, AppEvent)>,
    pub dismiss: Option<AppEvent>,
}

impl NoticeLine {
    fn failed(title: &str, technical: &str, action: Option<(&'static str, AppEvent)>) -> NoticeLine {
        let shown = chrome_controls::status::failure(title, "", technical);
        NoticeLine { title: title.to_owned(), reason: shown.reason.map(str::to_owned), details: shown.details.map(str::to_owned), tone: Severity::Error, action, dismiss: None }
    }

    fn status(&self) -> kit_ui::Status<'_> {
        let tone = if self.tone == Severity::Error { kit_ui::StatusTone::Error } else { kit_ui::StatusTone::Warning };
        let shown = kit_ui::Status::new(tone, &self.title).reason(self.reason.as_deref().unwrap_or_default()).details(self.details.as_deref().unwrap_or_default());
        match &self.action {
            Some((label, _)) => shown.action(label),
            None => shown,
        }
    }
}

pub(crate) fn notice_lines(app: &App) -> Vec<NoticeLine> {
    let mut lines = Vec::new();
    let folders = app.folders();
    let settings = || Some((OPEN_FOLDER_SETTINGS, AppEvent::Go(Location::Settings(app_state::app::Section::Folders))));
    let unset = |title: &str, reason: &str| NoticeLine { title: title.to_owned(), reason: Some(reason.to_owned()), details: None, tone: Severity::Warning, action: settings(), dismiss: None };
    let in_campaign = app.campaigns().shown().is_some();
    if in_campaign && folders.game.is_none() {
        lines.push(unset(GAME_FOLDER_UNSET, GAME_FOLDER_NOTICE));
    }
    if in_campaign && folders.user.is_none() {
        lines.push(unset(USER_FOLDER_UNSET, USER_FOLDER_NOTICE));
    }
    for notice in app.notices().shown() {
        let flags = notice.about == app_state::notice::About::Fact(app_base::notices::FLAGS.into());
        if flags && matches!(notice.text.as_str(), app_base::art::NO_GAME_FOLDER | app_base::art::NO_USER_FOLDER) {
            continue;
        }
        let dismiss = (notice.dismissal != app_state::notice::Dismissal::BySender).then(|| AppEvent::Notice(app_state::notice::NoticeEvent::Dismiss(notice.about.clone())));
        let retry = flags.then_some((TRY_AGAIN, AppEvent::RetryArt));
        let shown = NoticeLine::failed(app_base::notices::title(&notice.about), &notice.text, retry);
        lines.push(NoticeLine { tone: Severity::Warning, dismiss, ..shown });
    }
    let retry_popout = || Some((TRY_AGAIN, AppEvent::PopOut(app_state::map::PopOutEvent::Retry)));
    if let app_state::map::Window::Failed { why } = app.popout().state() {
        lines.push(NoticeLine::failed(POPOUT_STOPPED, why, retry_popout()));
    }
    if let Some(why) = app.popout().refused() {
        lines.push(NoticeLine::failed(POPOUT_NOT_MOVED, why, retry_popout()));
    }
    for save in failed_saves(app) {
        if let Some(why) = save.why {
            lines.push(NoticeLine::failed(save.title, why, Some((TRY_AGAIN, save.retry))));
        }
    }
    lines.sort_by_key(|line| line.tone != Severity::Error);
    lines
}

pub(crate) fn notices_popover(ctx: &egui::Context, kit: &Kit, app: &App, id: egui::Id, anchor: kit_ui::AnchorRect, acts: &mut Vec<Act>) {
    let lines = notice_lines(app);
    if lines.is_empty() {
        kit_ui::popover_close(ctx, id, false);
        return;
    }
    let kit = kit.compact();
    let config = kit_ui::PopoverConfig::new(id, anchor, NOTICES).align(kit_ui::PopoverAlign::End).width(kit.c.notices_popover_width).padding(egui::Vec2::splat(kit.c.widget_menu_pad)).opener(kit_ui::popover_opener(ctx, id));
    let last = lines.len() == 1;
    let out = crate::menu::popover(ctx, &kit, config, |m| {
        m.boxed(taffy::Style { padding: crate::menu::build::pad(m.kit.menu.pad_x, m.kit.menu.pad_y), ..crate::menu::build::row(0.0) }, |m| m.group(NOTICES));
        for (at, line) in lines.into_iter().enumerate() {
            if at > 0 {
                m.rule();
            }
            let shown = line.status();
            let act = match m.status_row(id.with(("notice", at)), &shown, line.dismiss.is_some()) {
                Some(crate::menu::build::StatusPress::Press(press)) => kit_ui::status_act(Some(press), &shown, || line.action.clone().map(|(_, event)| Act::app(event))),
                Some(crate::menu::build::StatusPress::Dismiss) => line.dismiss.clone().map(Act::app),
                None => None,
            };
            if let Some(act) = act {
                let closes = matches!(act, Act::App(_)) && last;
                acts.push(act);
                if closes {
                    m.scope.close();
                }
            }
        }
    });
    if out.closed {
        kit_ui::popover_close(ctx, id, false);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FailedSave<'a> {
    pub key: &'static str,
    pub title: &'static str,
    pub why: Option<&'a str>,
    pub tries: Option<String>,
    pub retry: AppEvent,
}

impl FailedSave<'_> {
    pub(crate) fn row(&self, m: &mut crate::menu::Menu<'_>, acts: &mut Vec<Act>) {
        let shown = self.status();
        let press = m.status(egui::Id::new(("failed save", self.key)), &shown);
        acts.extend(kit_ui::status_act(press, &shown, || Some(Act::app(self.retry.clone()))));
    }

    fn status(&self) -> chrome_controls::status::Status<'_> {
        match self.why {
            Some(why) => {
                let shown = chrome_controls::status::failure(self.title, TRY_AGAIN, why);
                match &self.tries {
                    Some(tries) => shown.quantity(tries),
                    None => shown,
                }
            }
            None => chrome_controls::status::Status { tone: chrome_controls::status::Tone::Busy, title: self.title, quantity: None, action: None, reason: None, details: None },
        }
    }
}

fn failed_save<'a, T: app_state::document::Document>(document: &'a app_state::document::Persisted<T>, (failed, again): (&'static str, &'static str), retry: AppEvent) -> Option<FailedSave<'a>> {
    let tries = (document.failures() > 1).then(|| format!("{} Tries", document.failures()));
    match document.state() {
        app_state::document::Save::Failed { why, .. } => Some(FailedSave { key: failed, title: failed, why: Some(why), tries, retry }),
        app_state::document::Save::Saving { .. } if document.retrying() => Some(FailedSave { key: failed, title: again, why: None, tries: None, retry }),
        _ => None,
    }
}

pub(crate) fn failed_saves(app: &App) -> Vec<FailedSave<'_>> {
    use app_state::document::SaveEvent::Retry;
    [
        failed_save(app.settings(), (SETTINGS_NOT_SAVED, SAVING_SETTINGS_AGAIN), AppEvent::SettingsWrite(Retry)),
        failed_save(app.layouts(), (PAGES_NOT_SAVED, SAVING_PAGES_AGAIN), AppEvent::LayoutsWrite(Retry)),
        failed_save(app.notes(), (NOTES_NOT_SAVED, SAVING_NOTES_AGAIN), AppEvent::NotesWrite(Retry)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub(crate) fn unsaved_page(app: &App, page: &app_state::layout::Page) -> bool {
    let layouts = app.layouts();
    layouts.failures() > 0 && layouts.disk().pages.iter().find(|held| held.id == page.id) != Some(page)
}

pub(crate) fn failed_saves_over(ctx: &egui::Context, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    let failed = failed_saves(app);
    if failed.is_empty() || matches!(app.location(), Location::Settings(_)) {
        crate::menu::toast::hold_lane(ctx, 0.0);
        return;
    }
    let c = &kit.c;
    let bounds = ctx.content_rect().shrink(c.toast_edge);
    let card = crate::menu::host::notice(ctx, kit, egui::Id::new("failed saves"), bounds, egui::Align2::CENTER_BOTTOM, 1.0, |m| {
        for (at, save) in failed.iter().enumerate() {
            if at > 0 {
                m.rule();
            }
            save.row(m, acts);
        }
    });
    crate::menu::toast::hold_lane(ctx, card.rect.height() + c.notice_gap);
}

fn grid(ui: &mut egui::Ui, page: &app_state::layout::PageId, (height, inset, window_edge): (f32, f32, f32), scroll_by: f32, scroll_to: Option<f32>, expanded: bool) -> (egui::Rect, f32) {
    let reveal = ui.data_mut(|data| {
        let id = egui::Id::new(crate::arrange::GRID_REVEAL);
        let held = data.get_temp::<egui::Rect>(id);
        data.remove::<egui::Rect>(id);
        held
    });
    let area = egui::ScrollArea::vertical().id_salt(("grid", page)).auto_shrink([false, false]).animated(false);
    let area = if expanded { area.scroll_source(egui::scroll_area::ScrollSource::NONE).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden) } else { area };
    let (scroll_by, reveal) = if expanded { (0.0, None) } else { (scroll_by, reveal) };
    let area = match scroll_to {
        Some(offset) => area.vertical_scroll_offset(offset),
        None => area,
    };
    let mut viewport = ui.max_rect().shrink2(egui::vec2(0.0, inset));
    viewport.max.x = (viewport.right() - window_edge).max(viewport.left());
    let mut framed = ui.new_child(egui::UiBuilder::new().max_rect(viewport));
    let bar = &mut framed.spacing_mut().scroll;
    bar.dormant_handle_opacity = bar.active_handle_opacity;
    bar.floating_width = bar.bar_width.min(inset);
    bar.bar_width = inset;
    let output = area.show(&mut framed, |ui| {
        if scroll_by != 0.0 {
            ui.scroll_with_delta(egui::vec2(0.0, -scroll_by));
        }
        if let Some(within) = reveal {
            ui.scroll_to_rect(within.translate(ui.max_rect().min.to_vec2()), None);
        }
        ui.set_min_height(height);
        ui.allocate_space(egui::vec2(ui.available_width(), height));
    });
    (output.inner_rect, output.state.offset.y)
}

fn empty_analytics_page(ui: &mut egui::Ui, kit: &Kit, acts: &mut Vec<Act>) {
    let state = kit_ui::EmptyState { icon: crate::icons::Icon::Grid, title: EMPTY_PAGE, action: Some((Some(crate::icons::Icon::Plus), crate::arrange::ADD_WIDGET)) };
    let centre_y = ui.max_rect().center().y;
    if kit_ui::bare_empty_state(ui, kit, egui::Id::new("empty analytics page"), centre_y, &state, None) == Some(kit_ui::EmptyPress::Primary) {
        acts.push(Act::app(AppEvent::Pages(PagesEvent::Picker)));
    }
}

fn no_campaign(ui: &mut egui::Ui, kit: &Kit, salt: &str, acts: &mut Vec<Act>) {
    use crate::icons::Icon;
    let open = (Some(Icon::File), OPEN_REPLAY);
    #[cfg(windows)]
    let (primary, secondary) = ((Some(Icon::Recorder), RECORD_CAMPAIGN), Some(open));
    #[cfg(not(windows))]
    let (primary, secondary) = (open, None);
    let state = kit_ui::EmptyState { icon: Icon::File, title: NO_CAMPAIGN, action: Some(primary) };
    let centre_y = ui.ctx().content_rect().center().y;
    match kit_ui::bare_empty_state(ui, kit, egui::Id::new(("empty no campaign", salt)), centre_y, &state, secondary) {
        #[cfg(windows)]
        Some(kit_ui::EmptyPress::Primary) => acts.push(Act::OpenRecorder),
        Some(_) => acts.push(Act::PickRecording { replace_failed: None }),
        None => {}
    }
}

fn speed_steps(app: &App, filled: f32) -> crate::frame::Steps {
    let (scale, chosen) = (app.speed_scale(), app.chosen_speed());
    crate::frame::Steps { level: scale.level_of(chosen), filled, hovers: std::array::from_fn(|at| scale.hover(u8::try_from(at + 1).unwrap_or(u8::MAX))), missing: scale.missing().map(str::to_owned), spoken: scale.spoken(chosen) }
}

pub fn map_plate(ui: &mut egui::Ui, kit: &Kit, at: app_state::map::MapSurface, acts: &mut Vec<Act>) {
    let (title, action) = crate::popout::plate(at);
    let pressed = kit_ui::empty_state(
        ui,
        kit,
        egui::Id::new("map plate"),
        kit_ui::EmptyState { icon: if at == app_state::map::MapSurface::PopOut { crate::icons::Icon::External } else { crate::icons::Icon::Map }, title, action: action.map(|label| (None, label)) },
    );
    if pressed && let Some(event) = crate::popout::plate_act(at, None) {
        acts.push(Act::app(event));
    }
}

fn map_refused_note(ui: &mut egui::Ui, kit: &Kit, refused: &str, acts: &mut Vec<Act>) {
    let shown = kit_ui::Status::new(kit_ui::StatusTone::Warning, MAP_NOT_FOLLOWING).details(refused);
    let press = kit_ui::status(ui, kit, egui::Id::new("map not following"), &shown, kit_ui::StatusLayout::Inline, kit_ui::Disclosure::Host);
    acts.extend(kit_ui::status_act(press, &shown, || None));
}

fn map_loading(parts: Option<&str>) -> Option<kit_ui::Status<'_>> {
    parts.map(|parts| kit_ui::Status::new(kit_ui::StatusTone::Busy, crate::map::LOADING_MAP).reason(parts))
}

fn opening_plate(ui: &mut egui::Ui, kit: &Kit, id: egui::Id) {
    kit_ui::status(ui, kit, id, &kit_ui::Status::new(kit_ui::StatusTone::Busy, OPENING), kit_ui::StatusLayout::Plate, kit_ui::Disclosure::Host);
}

fn failure_plate(ui: &mut egui::Ui, kit: &Kit, id: egui::Id, shown: &kit_ui::Status<'_>, disclosure: kit_ui::Disclosure, recover: Act, acts: &mut Vec<Act>) {
    let press = kit_ui::status(ui, kit, id, shown, kit_ui::StatusLayout::Plate, disclosure);
    match kit_ui::status_act(press, shown, || Some(recover)) {
        Some(Act::CopyText(details)) => ui.ctx().copy_text(details),
        action => acts.extend(action),
    }
}

pub fn map_failure<'a>(app: &App, why: &'a str) -> (kit_ui::Status<'a>, Act) {
    use app_base::ui_types::Folder;
    let folders = app.folders();
    let recovery = crate::map::recovery(folders.game.is_some() && folders.user.is_some(), why);
    if recovery == crate::map::Recovery::Folders {
        if app.session().game.is_none() && (folders.game.is_none() || why.contains(dashboard_core::config::MISSING_GAME)) {
            return (chrome_controls::status::failure(crate::map::COULD_NOT_OPEN, "Find Game…", why), Act::PickFolder(Folder::Game));
        }
        if app.session().user.is_none() && (folders.user.is_none() || why.contains(dashboard_core::config::MISSING_USER)) {
            return (chrome_controls::status::failure(crate::map::COULD_NOT_OPEN, "Browse…", why), Act::PickFolder(Folder::User));
        }
    }
    let act = match recovery {
        crate::map::Recovery::Folders => Act::app(AppEvent::Go(Location::Settings(app_state::app::Section::Folders))),
        crate::map::Recovery::Retry => Act::RetryMap,
    };
    (chrome_controls::status::failure(crate::map::COULD_NOT_OPEN, recovery.label(), why), act)
}

fn page(ui: &mut egui::Ui, kit: &Kit, shown: &Shown<'_>, acts: &mut Vec<Act>) {
    let app = shown.app;
    let open = app.campaigns().shown().is_some();
    let shown_role = app.campaigns().shown_role();
    let opening = shown_role.and_then(|role| app.campaigns().slot(role)).is_some_and(|slot| matches!(slot.state(), Campaign::Opening { .. }));
    if opening && shown_role.is_some_and(|role| shown.upgrades.contains_key(&role)) {
        return;
    }
    let failed = shown_role.and_then(|role| app.campaigns().slot(role)).and_then(|slot| match slot.state() {
        Campaign::Failed { why, gone, .. } => Some((why.as_str(), *gone)),
        _ => None,
    });
    if let (Some((why, gone)), Location::Map | Location::Analytics, Some(role)) = (failed, app.page(), shown_role) {
        let failure = crate::library_controls::Failure::of(app, why, gone);
        failure_plate(ui, kit, egui::Id::new("empty campaign failed"), &open_failure(why, failure), kit_ui::Disclosure::Host, failure.act(role), acts);
        return;
    }
    let elsewhere = app.map_place().filter(|at| *at != app_state::map::MapSurface::Page);
    match app.page() {
        Location::Map if elsewhere.is_some() => {
            if let Some(at) = elsewhere {
                map_plate(ui, kit, at, acts);
            }
        }
        Location::Map => match shown.map {
            Some(app_state::map::MapView::Failed { why, .. }) => {
                let (shown, recover) = map_failure(app, why);
                failure_plate(ui, kit, egui::Id::new("empty map failed"), &shown, kit_ui::Disclosure::Host, recover, acts);
            }
            _ if opening => opening_plate(ui, kit, egui::Id::new("empty map opening")),
            Some(app_state::map::MapView::Creating { .. }) => {
                opening_plate(ui, kit, egui::Id::new("empty map creating"));
            }
            _ if !open => no_campaign(ui, kit, "map", acts),
            _ => {
                crate::access::graft(ui, shown.map_access.as_ref(), acts);
                if let Some(refused) = shown.map_refused {
                    map_refused_note(ui, kit, refused, acts);
                }
                kit_ui::status_over(ui.ctx(), kit, egui::Id::new("map loading"), ui.max_rect(), map_loading(shown.map_loading.as_deref()).as_ref());
            }
        },
        Location::Analytics if opening => opening_plate(ui, kit, egui::Id::new("empty analytics opening")),
        Location::Analytics if !open => no_campaign(ui, kit, "analytics", acts),
        Location::Analytics => {}
        Location::Settings(_) => {}
    }
}

fn detail_modal(ctx: &egui::Context, kit: &Kit, (detail, wrap): (&FailureDetail, bool), acts: &mut Vec<Act>) {
    let out = crate::menu::modal::dialog(ctx, kit, egui::Id::new("failure details"), &detail.title, |m| {
        crate::settings_page::report(m, egui::Id::new("failure details report"), wrap, &detail.detail);
        m.buttons(|m| {
            if m.button(Kind::Secondary, Size::Regular, COPY_DETAILS).clicked() {
                acts.push(Act::CopyText(detail.detail.clone()));
            }
            if m.button(Kind::Primary, Size::Regular, CLOSE_DETAILS).clicked() {
                acts.push(Act::CloseDetail);
            }
        });
    });
    if out.dismissed {
        acts.push(Act::CloseDetail);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use app_state::library::LibraryEvent;
    use app_state::playback::PlaybackEvent;

    struct Mono;

    impl scene_marks::TextMeasure for Mono {
        fn shape(&self, text: &str, style: &scene_style::TypeStyle, _: Option<f32>) -> scene_marks::ShapedText {
            scene_marks::ShapedText { width: text.chars().count() as f32 * style.size * 0.55, ascent: style.size * 0.8, descent: style.size * 0.2, ..Default::default() }
        }
    }

    const MONO: Mono = Mono;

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
            paths: app_state::settings::PathSyntax::Unix,
            grid: app_state::layout::GridMetrics { row: 16.0, gap: 8.0, least: 300.0 },
        })
        .0
    }

    fn empty_shown<'a>(app: &'a App, unavailable: &'a BTreeMap<app_state::layout::ViewRef, String>, refused: &'a crate::settings_page::DraftRefused, map_inputs: crate::map_gear::Inputs<'a>) -> Shown<'a> {
        Shown {
            app,
            map: None,
            map_refused: None,
            map_loading: None,
            page_note: None,
            map_pane_cut: None,
            upgrades: BTreeMap::new(),
            map_tile: None,
            grid_height: 0.0,
            grid_inset: 0.0,
            semantics: &[],
            spots: &[],
            tooltips: &[],
            row_choices: None,
            widget_country_name: &|_, _| None,
            cells: None,
            unavailable,
            map_still: None,
            header: None,
            diagnostics: None,
            draft_refused: refused,
            detail: None,
            icon_menu: None,
            fonts: None,
            uses: &[],
            inspected: None,
            pointer: None,
            announcement: None,
            map_access: None,
            map_ring: None,
            details: &[],
            aircraft: None,
            recording: None,
            export: crate::export::dialog::Shown::default(),
            map_inputs,
            encoders: None,
            version: "0.1.0",
            text: &MONO,
            brand: None,
            maximised: false,
        full_screen: false,
            agent: None,
        }
    }

    pub(crate) fn listed_app(open: &[&str], library: &[&str]) -> App {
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
            paths: app_state::settings::PathSyntax::Unix,
            grid: app_state::layout::GridMetrics { row: 16.0, gap: 8.0, least: 300.0 },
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
            let branch = Branch { id: 0, player_slot: None, extent: playback_clock::Extent { first: 0, last: 10 }, gaps: Vec::new(), fork: None, joins: Vec::new(), main: true };
            let recording = Recording { id: RecordingId(format!("id-{name}")), origin: (*name).into(), revision: String::new(), path: at(name), name: (*name).to_owned(), branches: vec![branch], notices: Vec::new(), map_levels: Default::default() };
            assert!(app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording })).applied());
        }
        app.step(AppEvent::Go(Location::Map));
        app
    }

    #[test]
    fn an_unheld_value_leads_with_its_name_and_its_cause_follows_and_long_lists_collapse() {
        let group = |cause, data: &[&str]| unheld::Group { cause, reason: "the stored layout is unread".into(), data: data.iter().map(|data| ((*data).to_owned(), None)).collect() };
        let overhaul = || Some(unheld::Cause::Mod { name: "Overhaul".into() });
        let unheld = |names: &[&str], reason: &str| UnheldRow { names: names.iter().map(|name| (*name).to_owned()).collect(), reason: reason.to_owned() };
        assert_eq!(unheld_row(&group(overhaul(), &["Fuel"]), 5), unheld(&["Fuel"], "Overhaul changes how this is stored"));
        assert_eq!(unheld_row(&group(overhaul(), &["Fuel", "Oil"]), 5), unheld(&["Fuel", "Oil"], "Overhaul changes how these are stored"));
        assert_eq!(unheld_row(&group(Some(unheld::Cause::Dlc { name: "Naval pack".into() }), &["Ships"]), 5), unheld(&["Ships"], "Requires Naval pack"));
        assert_eq!(unheld_row(&group(None, &["Men", "Casualties"]), 1), unheld(&["Men", "+1"], "the stored layout is unread"));
        let dated = unheld::Group { data: vec![("Men".into(), Some(0))], ..group(None, &[]) };
        assert_eq!(unheld_row(&dated, 5).names, [format!("Men · {}", widget_core::date::format_date_time(0))], "a value read at one hour names it after the value");
        let names: Vec<String> = (0..8).map(|at| format!("Data {at}")).collect();
        assert_eq!(shown_names(&names, 5), ["Data 0", "Data 1", "Data 2", "Data 3", "Data 4", "+3"]);
        let with = crate::io::RecordedWith { game_version: "v1".into(), format: Some(42), recorder: Some("1.4.2".into()), mods: vec!["Overhaul".into()], dlc: Vec::new(), histories: 3 };
        let shown = |with: &crate::io::RecordedWith| recorded_with_rows(with, 5).into_iter().map(|row| (row.label, row.value)).collect::<Vec<_>>();
        let row = |label: &'static str, value: &str| (label, value.to_owned());
        assert_eq!(shown(&with), [row(GAME, "v1"), row(FORMAT, "42"), row(RECORDER, "1.4.2"), row(MODS, "Overhaul"), row(HISTORIES, "3")]);
        let mods = |with: &crate::io::RecordedWith| recorded_with_rows(with, 5).into_iter().find(|row| row.label == MODS).map(|row| (row.names, row.hover));
        assert_eq!(mods(&with), Some((None, Some("Overhaul".into()))), "one mod is named on its row, and in full on hover");
        let many = crate::io::RecordedWith { mods: (0..8).map(|at| format!("Mod {at}")).collect(), ..with.clone() };
        assert_eq!(shown(&many)[3], row(MODS, "8"));
        assert_eq!(mods(&many), Some((Some("Mod 0, Mod 1, Mod 2, Mod 3, Mod 4, +3".into()), Some("Mod 0\nMod 1\nMod 2\nMod 3\nMod 4\nMod 5\nMod 6\nMod 7".into()))), "a long list collapses under its count and reads in full on hover");
        assert_eq!(recorded_with_rows(&with, 5)[1].hover.as_deref(), Some("Every recording opens in every later version"), "the format's meaning is on hover, never inline");
        let unread = crate::io::RecordedWith { format: None, recorder: None, ..with.clone() };
        assert_eq!(shown(&unread)[1..3], [row(FORMAT, RECORDED_WITH_UNKNOWN), row(RECORDER, RECORDED_WITH_UNKNOWN)], "a header or identity without the fact says Not Recorded, never a guess");
        let with = crate::io::RecordedWith { dlc: (0..24).map(|at| format!("dlc{at:03}_pack")).collect(), ..with };
        assert_eq!(shown(&with), [row(GAME, "v1"), row(FORMAT, "42"), row(RECORDER, "1.4.2"), row(MODS, "Overhaul"), row(DLC, "24"), row(HISTORIES, "3")], "the panel counts the DLC");
        assert_eq!(recorded_with_rows(&with, 5)[4].hover.as_deref().map(|all| all.lines().count()), Some(24), "every DLC is named on hover");
        let sentence = unheld::Group { cause: None, reason: "This recording holds no localisation.".into(), data: vec![("Name".into(), None), ("Commander".into(), None)] };
        assert_eq!(unheld_row(&sentence, 5), unheld(&["Name", "Commander"], "This recording holds no localisation"));
    }

    #[test]
    fn recording_details_list_each_reason_once_grouped_by_fact() {
        let notices = [
            Notice::UnrecognisedBuild { version: "build one".into() },
            Notice::Partial { detail: "the recorder stopped".into() },
            Notice::UnrecognisedBuild { version: "build one".into() },
            Notice::UnrecognisedBuild { version: "build two".into() },
            Notice::MapOnly { omits: "every dashboard".into() },
            Notice::Analytics { detail: "still open for recording".into() },
        ];
        assert_eq!(
            detail_groups(&notices),
            vec![
                (GAME_VERSION_UNVERIFIED, vec!["build one".to_owned(), "build two".to_owned()]),
                (PARTIAL_RECORDING, vec!["the recorder stopped".to_owned()]),
                (MAP_AND_BATTLES_ONLY, vec!["every dashboard".to_owned()]),
                (ANALYTICS, vec!["still open for recording".to_owned()]),
            ]
        );
        assert_eq!(details_label(0), RECORDING_DETAILS, "nothing to report adds no count");
        assert_eq!(details_label(3), format!("{RECORDING_DETAILS} · 3"));
    }


    type Node = (String, Option<String>, Option<egui::Pos2>, egui::accesskit::Role);

    struct Drive {
        ctx: egui::Context,
        kit: Kit,
        frame: crate::frame::Frame,
        search: String,
        time: f64,
        size: (f32, f32),
    }

    impl Drive {
        fn new(size: (f32, f32)) -> Drive {
            let (styled, ctx) = crate::popovers::tests::kit_and_context();
            Drive { kit: Kit::new(&styled.tokens, &styled.styles, true), ctx, frame: crate::frame::Frame::default(), search: String::new(), time: 0.0, size }
        }

        fn run(&mut self, shown: &Shown<'_>, events: Vec<egui::Event>) -> (Vec<Act>, Vec<Node>) {
            self.time += 0.05;
            let Drive { ctx, kit, frame, search, time, size } = self;
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size.0, size.1));
            let model = shell_model(ctx, kit, shown, screen, (frame, search.as_str()), 0.05);
            let laid = crate::frame::lay_out(&model, *size, &kit.tokens, &kit.c, &MONO, &frame.scroll, true);
            let mut acts = Vec::new();
            let main = crate::frame::input::egui_rect(laid.main);
            frame.laid = Some(Arc::new(laid));
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), time: Some(*time), events, ..Default::default() }, |ui| {
                crate::frame::input::interact(ui, frame, crate::frame::input::Wiring { kit, shown, model: &model, search, acts: &mut acts });
                if shown.app.campaigns().shown_role().is_none() {
                    ui.scope_builder(egui::UiBuilder::new().max_rect(main), |ui| page(ui, kit, shown, &mut acts));
                } else {
                    let _ = ui.interact(main, egui::Id::new("dashboard grid stand-in"), egui::Sense::click_and_drag());
                }
                crate::settings_page::folder_setup(ui.ctx(), kit, shown.app, &mut acts);
            });
            out.textures_delta.clear();
            let nodes = out
                .platform_output
                .accesskit_update
                .map(|update| {
                    update
                        .nodes
                        .iter()
                        .filter_map(|(_, node)| node.label().or(node.value()).map(|label| (label.to_owned(), node.description().map(str::to_owned), node.bounds().map(|at| egui::pos2(((at.x0 + at.x1) / 2.0) as f32, ((at.y0 + at.y1) / 2.0) as f32)), node.role())))
                        .collect()
                })
                .unwrap_or_default();
            (acts, nodes)
        }

        fn settle(&mut self, shown: &Shown<'_>) -> Vec<Node> {
            self.run(shown, Vec::new());
            self.run(shown, Vec::new()).1
        }

        fn click(&mut self, shown: &Shown<'_>, at: egui::Pos2) -> Vec<Act> {
            let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            self.run(shown, vec![egui::Event::PointerMoved(at), press(true)]);
            self.run(shown, vec![press(false)]).0
        }
    }

    fn centre_of(nodes: &[Node], label: &str) -> Option<egui::Pos2> {
        nodes.iter().find(|(at, ..)| at == label).and_then(|(.., at, _)| *at)
    }

    fn has(nodes: &[Node], label: &str) -> bool {
        nodes.iter().any(|(at, ..)| at == label)
    }

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    macro_rules! shown_for {
        ($app:expr, $shown:ident) => {
            let (unavailable, refused) = (BTreeMap::new(), crate::settings_page::DraftRefused::default());
            let (game, mods) = (crate::map_settings::GameSettings::default(), crate::map_mods::Mods::default());
            let $shown = empty_shown($app, &unavailable, &refused, crate::map_gear::Inputs { game: &game, countries: &[], mods: &mods, visual_notes: Vec::new() });
        };
    }

    #[test]
    fn a_revealed_widget_scrolls_into_the_grid_wherever_the_grid_sits_this_frame() {
        const INSET: f32 = 6.0;
        let within = egui::Rect::from_min_max(egui::pos2(0.0, 1176.0), egui::pos2(452.0, 1502.0));
        for top in [126.0, 204.0] {
            let ctx = egui::Context::default();
            let view = egui::Rect::from_min_max(egui::pos2(232.0, top), egui::pos2(1600.0, 1000.0));
            let mut offset = 0.0;
            for (at, time) in [0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0].into_iter().enumerate() {
                let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0))), time: Some(time), ..Default::default() };
                ctx.run_ui(input, |ui| {
                    if at == 1 {
                        ui.data_mut(|data| data.insert_temp(egui::Id::new(crate::arrange::GRID_REVEAL), within));
                    }
                    ui.scope_builder(egui::UiBuilder::new().max_rect(view), |ui| offset = grid(ui, &app_state::layout::PageId("overview".into()), (1600.0, INSET, 0.0), 0.0, None, false).1);
                }).textures_delta.clear();
            }
            let shown = within.translate(egui::vec2(0.0, top + INSET - offset));
            assert!(shown.top() >= top + INSET && shown.bottom() <= 1000.0 - INSET + 0.5, "with the grid from {top} the widget and its margin come fully into the viewport, which stops short of the header and the window's foot by the grid's inset: {shown:?} at offset {offset}");
        }
    }

    #[test]
    fn each_analytics_page_keeps_its_own_scroll_and_a_page_never_scrolled_opens_at_the_top() {
        let ctx = egui::Context::default();
        let view = egui::Rect::from_min_max(egui::pos2(232.0, 126.0), egui::pos2(1600.0, 1000.0));
        let (first, second) = (app_state::layout::PageId("first".into()), app_state::layout::PageId("second".into()));
        let mut frame = 0.0;
        let mut show = |page: &app_state::layout::PageId, scroll_to: Option<f32>, by: f32| {
            let mut offset = f32::NAN;
            frame += 0.1;
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0))), time: Some(frame), ..Default::default() };
            ctx.run_ui(input, |ui| {
                ui.scope_builder(egui::UiBuilder::new().max_rect(view), |ui| offset = grid(ui, page, (3000.0, 0.0, 0.0), by, scroll_to, false).1);
            })
            .textures_delta
            .clear();
            offset
        };
        show(&first, None, 0.0);
        show(&first, Some(400.0), 0.0);
        assert_eq!(show(&first, None, 0.0), 400.0, "the first page scrolled");
        assert_eq!(show(&first, None, 80.0), 480.0, "the wheel moves the page on the input frame");
        assert_eq!(show(&first, None, -20.0), 460.0, "a reversal takes effect immediately");
        assert_eq!(show(&second, None, 0.0), 0.0, "a page never scrolled opens at the top, whatever the last page was scrolled to");
        assert_eq!(show(&first, None, 0.0), 460.0, "the first page comes back where it was left");
    }

    #[test]
    fn a_page_keeps_its_frame_while_an_unfocused_map_widget_shows_the_same_controls_and_redraws_when_they_change() {
        use egui::accesskit::{Node, NodeId, Role, Tree, TreeId, TreeUpdate};
        let mut app = test_app(320);
        app.step(AppEvent::Go(Location::Analytics));
        let (unavailable, refused) = (BTreeMap::new(), crate::settings_page::DraftRefused::default());
        let (game, mods) = (crate::map_settings::GameSettings::default(), crate::map_mods::Mods::default());
        let bare = || empty_shown(&app, &unavailable, &refused, crate::map_gear::Inputs { game: &game, countries: &[], mods: &mods, visual_notes: Vec::new() });
        assert!(crate::kept::Inputs::keepable(&bare()), "the page alone keeps its frame");
        let tree = |name: &str| {
            let mut root = Node::new(Role::Canvas);
            root.set_children(vec![NodeId(2)]);
            let mut slot = Node::new(Role::Button);
            slot.set_label(name);
            TreeUpdate { nodes: vec![(NodeId(1), root), (NodeId(2), slot)], tree: Some(Tree::new(NodeId(1))), tree_id: TreeId::ROOT, focus: NodeId(1) }
        };
        let (first, again, renamed) = (tree("Political"), tree("Political"), tree("Resistance"));
        let with = |tree| Shown { map_access: Some(crate::access::MapTree { tree, scale: 1.0 }), ..bare() };
        let frame = crate::kept::Frame { size: [1200, 700], pixels_per_point: 1.0, zoom: 1.0, focused: true };
        assert!(crate::kept::Inputs::keepable(&with(&first)), "a map widget's controls in the tree do not stop the page keeping its frame");
        let kept = crate::kept::Inputs::of(&with(&first), frame);
        assert!(kept.same(&with(&again), frame, None), "the same controls keep the frame");
        assert!(!kept.same(&with(&renamed), frame, None), "a control the map names differently redraws the frame");
        assert!(!kept.same(&bare(), frame, None), "the map's controls leaving the tree redraws the frame");
    }

    #[test]
    fn a_double_click_on_the_rail_resets_the_sidebar_width() {
        let app = test_app(320);
        shown_for!(&app, shown);
        let mut drive = Drive::new((1200.0, 700.0));
        drive.settle(&shown);
        let laid = drive.frame.laid.clone().expect("a laid shell");
        let rail = crate::frame::layout::rail(&laid, drive.kit.c.rail_width).expect("a docked sidebar has a rail");
        let at = egui::pos2(rail.centre().x, rail.centre().y);
        assert!(drive.click(&shown, at).is_empty(), "one click changes nothing");
        let twice = drive.click(&shown, at);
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
        assert_eq!(widths, [app_state::settings::Settings::default().sidebar.width], "a double-click puts the sidebar back to its default width: {twice:?}");
    }

    #[test]
    fn every_window_edge_resizes_even_where_the_widgets_area_reaches_it() {
        use winit::window::ResizeDirection as D;
        let app = test_app(320);
        shown_for!(&app, shown);
        let (w, h) = (1200.0, 700.0);
        let mut drive = Drive::new((w, h));
        drive.settle(&shown);
        let edge = drive.kit.c.caption_resize_edge / 2.0;
        for (direction, at) in [(D::East, egui::pos2(w - edge, h / 2.0)), (D::South, egui::pos2(w / 2.0, h - edge)), (D::SouthEast, egui::pos2(w - edge, h - edge)), (D::West, egui::pos2(edge, h / 2.0))] {
            let layer = drive.ctx.layer_id_at(at);
            assert!(layer.is_some_and(|layer| layer.order != egui::Order::Background), "{direction:?}: the edge lies above the page, so the shell hands its press to the window: {layer:?}");
            let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            let mut acts = drive.run(&shown, vec![egui::Event::PointerMoved(at), press(true)]).0;
            acts.extend(drive.run(&shown, vec![egui::Event::PointerMoved(at - egui::vec2(12.0, 12.0))]).0);
            acts.extend(drive.run(&shown, vec![press(false)]).0);
            assert!(acts.iter().any(|act| matches!(act, Act::Window(WindowAsk::Resize(asked)) if *asked == direction)), "{direction:?}: a drag on the edge resizes the window: {acts:?}");
        }
    }

    #[test]
    fn a_save_upgrade_follows_its_campaign_through_the_archive_filter() {
        let mut app = listed_app(&["alpha", "bravo", "charlie"], &["alpha", "bravo", "charlie"]);
        let alpha = app.campaigns().holding(&std::path::PathBuf::from("/recordings/alpha.battleplan")).unwrap();
        app.step(AppEvent::Show(alpha));
        shown_for!(&app, shown);
        let mut shown = shown;
        let role = app.campaigns().holding(&std::path::PathBuf::from("/recordings/bravo.battleplan")).unwrap();
        let mut drive = Drive::new((1200.0, 800.0));
        let normal = drive.settle(&shown);
        shown.upgrades.insert(role, app_base::ui_types::SaveUpgrade { progress: Some(0.53) });
        let compact = drive.settle(&shown);
        let status = "Upgrading save format · bravo";
        let progress = centre_of(&compact, status).expect("progress for the upgrading save");
        for name in [shown_campaign("alpha"), show_campaign("bravo"), show_campaign("charlie")] {
            assert_eq!(centre_of(&compact, &name).unwrap(), centre_of(&normal, &name).unwrap(), "progress must not displace {name}");
        }
        assert!(progress.y > centre_of(&compact, &show_campaign("bravo")).unwrap().y);
        let track = drive.frame.laid.as_ref().unwrap().rect_of(crate::frame::Ctl::Upgrade(1)).unwrap();
        for point in [progress, egui::pos2(track.x1 - 1.0, progress.y)] {
            let actions = drive.click(&shown, point);
            assert!(actions.iter().any(|act| matches!(act, Act::App(event) if **event == AppEvent::Show(role))), "clicking the progress bar selects its campaign: {actions:?}");
        }
        assert!(!has(&compact, "Upgrading save format · alpha"));
        drive.click(&shown, centre_of(&compact, LIBRARY).unwrap());
        drive.search = "alpha".into();
        assert!(!has(&drive.settle(&shown), status));
        drive.search.clear();
        assert!(has(&drive.settle(&shown), status));
        shown.upgrades.clear();
        assert!(!has(&drive.settle(&shown), status));
    }

    #[test]
    fn the_library_lists_open_campaigns_first_filters_with_one_search_and_enter_takes_the_sole_match() {
        let runs: Vec<String> = (0..500).map(|at| format!("run {at:02}")).collect();
        let mut library = vec!["alpha", "bravo", "charlie"];
        library.extend(runs.iter().map(String::as_str));
        let mut app = listed_app(&["charlie"], &library);
        shown_for!(&app, shown);
        let mut drive = Drive::new((1200.0, 2400.0));
        let compact = drive.settle(&shown);
        assert!(has(&compact, &shown_campaign("charlie")) && !has(&compact, "alpha"), "only open or pinned campaigns belong beside navigation");
        let archive = centre_of(&compact, LIBRARY).expect("expand the archive");
        drive.click(&shown, archive);
        let all = drive.settle(&shown);
        assert!(!has(&all, ANALYTICS) && has(&all, SEARCH), "search has the whole sidebar");
        let charlie = centre_of(&all, &shown_campaign("charlie")).expect("the open campaign is listed");
        let alpha = centre_of(&all, "alpha").expect("an unopened recording is listed");
        assert!(charlie.y < alpha.y, "open campaigns come first: {charlie:?} {alpha:?}");
        assert!(!has(&all, "charlie"), "a recording already open is not listed twice");
        assert!(has(&all, "run 11") && !has(&all, "run 499"), "the archive draws the visible rows without paging");
        let pin = centre_of(&all, "Pin bravo").expect("a campaign can be pinned without loading it");
        let pinned = drive.click(&shown, pin);
        let [Act::App(edit)] = pinned.as_slice() else { panic!("{pinned:?}") };
        assert!(app.step((**edit).clone()).applied());
        shown_for!(&app, shown);
        let (region, extent) = drive.frame.laid.as_ref().unwrap().library.expect("the archive has a scroll region");
        let wheel = |by| egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, by), modifiers: egui::Modifiers::NONE, phase: egui::TouchPhase::Move };
        let row_step = drive.kit.c.lib_row_height + drive.kit.c.lib_list_gap;
        drive.run(&shown, vec![wheel(-1.0)]);
        assert_eq!((drive.frame.scroll.library, drive.frame.scroll.library_target), (row_step, row_step), "under reduced motion one wheel line moves one row immediately");
        drive.run(&shown, vec![wheel(1.0)]);
        assert_eq!((drive.frame.scroll.library, drive.frame.scroll.library_target), (0.0, 0.0), "a reversal stops immediately");
        let (track, thumb) = widget_core::list::rail(region, (0.0, region.height(), extent), &drive.kit.frame).expect("a draggable thumb");
        let start = egui::pos2(thumb.centre().x, thumb.centre().y);
        let bottom = egui::pos2(start.x, track.y1);
        let press = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        drive.run(&shown, vec![egui::Event::PointerMoved(start), press(start, true)]);
        drive.run(&shown, vec![egui::Event::PointerMoved(bottom)]);
        drive.run(&shown, vec![press(bottom, false)]);
        let end = drive.settle(&shown);
        assert!(has(&end, "run 499"), "the last entry is reachable in one scroll");
        drive.search.push_str("run 499");
        assert!(has(&drive.settle(&shown), "run 499"));
        drive.search.clear();
        assert!(has(&drive.settle(&shown), "alpha"), "clearing a query goes back to the start");

        drive.search.push_str("char");
        let found = drive.settle(&shown);
        assert!(has(&found, &shown_campaign("charlie")) && !has(&found, "alpha"), "one query filters the list: {found:?}");
        let field = found.iter().find(|(label, ..)| label == SEARCH).expect("the search field");
        assert_eq!(field.1.as_deref(), Some("Press Enter to show charlie."), "the sole match is said on the field");
        let clear = centre_of(&found, CLEAR_SEARCH).expect("a filled search offers Clear Search");
        drive.click(&shown, clear);
        assert!(drive.search.is_empty(), "Clear Search empties the field");
        assert!(drive.ctx.memory(|memory| memory.has_focus(search_id())), "and gives it the keyboard");

        drive.search.push_str("zz");
        let none = drive.settle(&shown);
        assert!(has(&none, NO_MATCHING_RECORDINGS), "nothing found says so: {none:?}");
        drive.run(&shown, vec![key(egui::Key::Escape)]);
        assert!(drive.search.is_empty(), "Escape clears a filled search");

        drive.search.push_str("alp");
        drive.ctx.memory_mut(|memory| memory.request_focus(search_id()));
        drive.settle(&shown);
        let (acts, _) = drive.run(&shown, vec![key(egui::Key::Enter)]);
        assert!(acts.contains(&Act::app(AppEvent::Open(std::path::PathBuf::from("/recordings/alpha.battleplan")))), "Enter opens the sole unopened match: {acts:?}");
        assert!(drive.search.is_empty(), "and empties the search");
        let compact = drive.settle(&shown);
        assert!(has(&compact, ANALYTICS) && has(&compact, "bravo") && !has(&compact, "run 01"), "a choice restores navigation and keeps pins handy");
        let unpin = centre_of(&compact, "Unpin bravo").unwrap();
        let unpinned = drive.click(&shown, unpin);
        let [Act::App(edit)] = unpinned.as_slice() else { panic!("{unpinned:?}") };
        assert!(app.step((**edit).clone()).applied());
        shown_for!(&app, shown);
        assert!(!has(&drive.settle(&shown), "bravo"));
    }

    #[test]
    fn the_library_plus_opens_a_recording_and_missing_folders_are_actionable_at_startup() {
        let mut app = listed_app(&[], &["alpha"]);
        shown_for!(&app, shown);
        let mut drive = Drive::new((1200.0, 900.0));
        let nodes = drive.settle(&shown);
        let plus = centre_of(&nodes, OPEN_RECORDING).expect("the Library heading offers Open a Recording…");
        assert_eq!(drive.click(&shown, plus), [Act::PickRecording { replace_failed: None }]);
        for control in [CAMPAIGN_MAP, ANALYTICS, PLAY, TIMELINE, HISTORY] {
            let at = centre_of(&nodes, control).unwrap_or_else(|| panic!("missing {control} in the empty window"));
            assert!(drive.click(&shown, at).is_empty(), "{control} needs a campaign");
        }
        #[cfg(windows)]
        {
            let recorder = centre_of(&nodes, OPEN_RECORDER).expect("the footer opens the recorder");
            assert_eq!(drive.click(&shown, recorder), [Act::OpenRecorder]);
        }
        assert!(app.folders().game.is_none() && app.campaigns().shown().is_none(), "the test starts with no game folder and no campaign");
        assert!(!has(&nodes, "Find Game…"), "a returning user sees the regular workspace");
        let mut first = app.settings().value().clone();
        first.review_folders = true;
        assert!(app.step(AppEvent::Settings(first)).applied());
        shown_for!(&app, shown);
        let nodes = drive.settle(&shown);
        use app_base::ui_types::Folder;
        for (label, folder) in [("Find Game…", Folder::Game), ("Browse…", Folder::User), ("Change…", Folder::Recordings)] {
            let button = centre_of(&nodes, label).unwrap_or_else(|| panic!("missing {label}"));
            assert_eq!(drive.click(&shown, button), [Act::PickFolder(folder)]);
        }
        assert!(!notice_lines(&app).iter().any(|line| line.title == GAME_FOLDER_UNSET));
        let (library, _) = library_lines(&drive.ctx, &shown, "", true);
        assert!(!library.iter().any(|line| matches!(line, crate::frame::LibLine::Action(_, crate::frame::Enter::Setup))), "the sidebar no longer repeats the notice: {library:?}");
    }

    #[test]
    fn a_recording_that_cannot_open_says_so_in_words_that_fit_and_offers_the_one_recovery_its_cause_allows() {
        use app_state::session::CampaignEffect;
        for (why, gone, action) in [
            ("The recording /recordings/bad.battleplan isn’t there any more.", true, "Locate file…"),
            ("This file isn’t a BattlePlan recording.", false, "Choose a replay…"),
            ("This file is not a BattlePlan recording", false, "Choose a replay…"),
            ("This recording was made with a newer BattlePlan than this one; update BattlePlan to open it", false, crate::update_entry::CHECK),
            ("The recording is locked.", false, TRY_AGAIN),
        ] {
            let mut app = listed_app(&["alpha"], &[]);
            let open = app.campaigns().shown_role().expect("alpha is shown");
            let effects = app.step(AppEvent::Open(std::path::PathBuf::from("/recordings/bad.battleplan"))).effects();
            let (role, token) = effects
                .iter()
                .find_map(|effect| match effect {
                    app_state::app::AppEffect::Campaign(role, CampaignEffect::Open { token, .. }) => Some((*role, *token)),
                    _ => None,
                })
                .expect("an open request");
            app.step(AppEvent::Campaign(role, CampaignEvent::NotOpened { token, why: why.into(), gone }));
            assert!(matches!(app.campaigns().slot(open).map(app_state::session::Slot::state), Some(Campaign::Open { .. })), "the campaign that was open stays open");
            shown_for!(&app, shown);
            let mut drive = Drive::new((1200.0, 900.0));
            let nodes = drive.settle(&shown);
            assert!(has(&nodes, &shown_campaign("bad")), "the row names the recording alone, so it fits: {nodes:?}");
            let title = match why {
                _ if gone => RECORDING_NOT_FOUND,
                app_base::chrome_host::NEWER_FORMAT => NEWER_REPLAY,
                _ => NOT_OPENED,
            };
            let named = nodes.iter().find(|(label, ..)| label == title).unwrap_or_else(|| panic!("the failure is named {title}: {nodes:?}"));
            if gone {
                assert_eq!(named.1.as_deref(), Some(NOT_FOUND_REASON));
                assert!(has(&nodes, chrome_controls::status::DETAILS));
            }
            assert_eq!(has(&nodes, TRY_AGAIN), action == TRY_AGAIN);
            let press = centre_of(&nodes, action).unwrap_or_else(|| panic!("{action} is shown: {nodes:?}"));
            let expected = match action {
                TRY_AGAIN => Act::app(AppEvent::Campaign(role, CampaignEvent::Retry)),
                crate::update_entry::CHECK => Act::app(AppEvent::Update(app_state::update::UpdateEvent::Check)),
                _ => Act::PickRecording { replace_failed: Some(role) },
            };
            assert!(drive.click(&shown, press).contains(&expected), "{action} acts on the failed campaign");
            if action == crate::update_entry::CHECK {
                use app_state::update::{Found, Offer, UpdateEvent, Updating};
                app.step(AppEvent::Update(UpdateEvent::Check));
                let Updating::Checking { token, .. } = *app.update().state() else { panic!("check started") };
                let found = Found::Available { version: "2.0.0".into(), offer: Offer::Update };
                app.step(AppEvent::Update(UpdateEvent::Checked { token, found }));
                let download = crate::library_controls::Failure::of(&app, why, gone);
                assert_eq!(download.label(), "Download update");
                assert_eq!(download.act(role), Act::app(AppEvent::Update(UpdateEvent::Download)));
                app.step(AppEvent::Update(UpdateEvent::Download));
                let Updating::Downloading { token, .. } = *app.update().state() else { panic!("download started") };
                app.step(AppEvent::Update(UpdateEvent::Downloaded { token, blocked: None }));
                let restart = crate::library_controls::Failure::of(&app, why, gone);
                assert_eq!(restart.label(), "Update and reopen");
                assert_eq!(restart.act(role), Act::UpdateAndReopen(role));
            }
        }
    }

    #[test]
    fn the_librarys_own_failures_name_what_failed_give_their_cause_on_hover_and_offer_try_again() {
        use app_state::library::{EditsEffect, EditsEvent, Job, LibraryEffect};
        let cause = "The drive holding this folder isn’t connected.";
        let mut app = listed_app(&[], &["alpha"]);
        let token = app.step(AppEvent::Library(LibraryEvent::Refresh)).effects().iter().find_map(|effect| match effect {
            app_state::app::AppEffect::Library(LibraryEffect::List { token, .. }) => Some(*token),
            _ => None,
        });
        assert!(app.step(AppEvent::Library(LibraryEvent::NotListed { token: token.expect("a refresh reads the folder"), why: cause.into() })).applied());
        let job = Job::Rename { recording: app_state::session::RecordingId("id-alpha".into()), path: std::path::PathBuf::from("/recordings/alpha.battleplan"), name: "Beta".into() };
        let token = app.step(AppEvent::Edits(EditsEvent::Do(job.clone()))).effects().iter().find_map(|effect| match effect {
            app_state::app::AppEffect::Edits(EditsEffect::Run { token, .. }) => Some(*token),
            _ => None,
        });
        assert!(app.step(AppEvent::Edits(EditsEvent::Done { token: token.expect("a rename runs"), result: Err(cause.into()) })).applied());
        shown_for!(&app, shown);
        let mut drive = Drive::new((1200.0, 900.0));
        let nodes = drive.settle(&shown);
        for title in [LIBRARY_UNREADABLE, job.failed()] {
            let named = nodes.iter().find(|(label, ..)| label == title).unwrap_or_else(|| panic!("{title} is shown: {nodes:?}"));
            assert_eq!(named.1.as_deref(), Some(cause), "{title} gives its cause for the hover, as every other failure does");
        }
        assert_eq!(nodes.iter().filter(|(label, ..)| label == TRY_AGAIN).count(), 2, "each offers Try Again: {nodes:?}");
        let change = centre_of(&nodes, CHOOSE_FOLDER).expect("the archive can be moved to a working folder");
        assert_eq!(drive.click(&shown, change), [Act::PickFolder(app_base::ui_types::Folder::Recordings)]);
        assert!(!has(&nodes, chrome_controls::status::DETAILS), "a cause that is a plain sentence needs no Details: {nodes:?}");
    }

    #[test]
    fn with_the_sidebar_out_of_view_the_title_bar_names_the_place_shown() {
        let crumb = |app: &App, size: (f32, f32)| {
            shown_for!(app, shown);
            let mut drive = Drive::new(size);
            drive.settle(&shown);
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size.0, size.1));
            shell_model(&drive.ctx, &drive.kit, &shown, screen, (&mut drive.frame, ""), 0.05).bar.breadcrumb
        };
        let mut app = listed_app(&["alpha"], &[]);
        assert!(app.step(AppEvent::Go(Location::Analytics)).applied());
        assert_eq!(crumb(&app, (1600.0, 900.0)), None, "the docked sidebar already names the page");
        let page = app.pages().document().pages.iter().find(|page| page.id == app.pages().document().shown).map(|page| app.pages().label(page).to_owned()).expect("a shown page");
        assert_eq!(crumb(&app, (800.0, 600.0)), Some((ANALYTICS.to_owned(), page.clone())), "a closed overlay sidebar leaves the bar to name the page");
        let Act::App(event) = sidebar_shown(&app, false) else { panic!("a settings change is an app event") };
        assert!(app.step(*event).applied());
        assert_eq!(crumb(&app, (1600.0, 900.0)), Some((ANALYTICS.to_owned(), page)), "and so does a hidden one");
        assert!(app.step(AppEvent::Go(Location::Map)).applied());
        assert_eq!(crumb(&app, (1600.0, 900.0)), Some((String::new(), CAMPAIGN_MAP.to_owned())));
        assert!(app.step(AppEvent::Go(Location::Settings(app_state::app::Section::Folders))).applied());
        assert_eq!(crumb(&app, (1600.0, 900.0)), Some((SETTINGS.to_owned(), crate::settings_page::section_label(app_state::app::Section::Folders).to_owned())));
    }

    #[test]
    fn notices_come_one_row_each_with_errors_first_and_a_dismissible_one_offers_its_cross() {
        let mut app = listed_app(&["alpha"], &["alpha"]);
        app.step(AppEvent::Notice(app_state::notice::NoticeEvent::Post {
            about: app_state::notice::About::Fact(app_base::notices::FLAGS.into()),
            text: app_base::art::NO_GAME_FOLDER.into(),
            dismissal: app_state::notice::Dismissal::ByUser,
        }));
        assert!(app.step(AppEvent::Notice(app_state::notice::NoticeEvent::Post { about: app_state::notice::About::Fact("recorder".into()), text: "The recorder stopped.".into(), dismissal: app_state::notice::Dismissal::ByUser })).applied());
        let lines = notice_lines(&app);
        let texts: Vec<&str> = lines.iter().map(|line| line.title.as_str()).collect();
        assert_eq!(texts, [GAME_FOLDER_UNSET, USER_FOLDER_UNSET, app_base::notices::NOTICE], "one row per notice, each named by what it's about");
        assert_eq!((lines[0].reason.as_deref(), lines[2].reason.as_deref()), (Some(GAME_FOLDER_NOTICE), Some("The recorder stopped.")), "a plain cause is the reason, on hover");
        assert!(lines[2].dismiss.is_some() && lines[2].action.is_none(), "a dismissible notice has its cross and no button");
        shown_for!(&app, shown);
        let mut drive = Drive::new((1200.0, 900.0));
        let icon = centre_of(&drive.settle(&shown), NOTICES).expect("the notice icon");
        drive.click(&shown, icon);
        let open = drive.settle(&shown);
        for text in texts {
            assert!(has(&open, text), "{text} is a row of the popover");
        }
        assert!(has(&open, DISMISS), "the dismissible row offers Dismiss");
    }

    #[test]
    fn a_save_that_fails_names_what_was_not_saved_and_keeps_the_path_and_os_reason_behind_details() {
        let mut app = listed_app(&[], &["alpha"]);
        let Act::App(event) = sidebar_shown(&app, false) else { panic!("a settings change is an app event") };
        let token = app.step(*event).effects().iter().find_map(|effect| match effect {
            app_state::app::AppEffect::Settings(app_state::document::SaveEffect::Write { token, .. }) => Some(*token),
            _ => None,
        });
        let why = "Couldn’t write D:\\BattlePlan\\settings.json: Access is denied. (os error 5)";
        app.step(AppEvent::SettingsWrite(app_state::document::SaveEvent::NotWritten(token.expect("the change is written"), why.into())));
        let lines = notice_lines(&app);
        let failed = lines.iter().find(|line| line.title == SETTINGS_NOT_SAVED).expect("the failed save is named by what wasn't saved");
        assert_eq!(failed.details.as_deref(), Some(why), "the path and OS message are kept for Details");
        assert_eq!(failed.action.as_ref().map(|(label, _)| *label), Some(TRY_AGAIN));
        assert!(lines.iter().all(|line| !line.title.contains("os error") && !line.title.contains(":\\")), "no title carries a path or an OS message");
        shown_for!(&app, shown);
        let mut drive = Drive::new((1200.0, 900.0));
        let first = drive.settle(&shown);
        assert!(has(&first, SETTINGS_NOT_SAVED) && has(&first, TRY_AGAIN), "the failed save shows by name with Try Again before anything is opened");
        let again = centre_of(&first, TRY_AGAIN).expect("the shown failure offers Try Again");
        assert!(drive.click(&shown, again).contains(&Act::app(AppEvent::SettingsWrite(app_state::document::SaveEvent::Retry))), "and Try Again writes the settings again");
        let icon = centre_of(&drive.settle(&shown), NOTICES).expect("the notice icon");
        drive.click(&shown, icon);
        let open = drive.settle(&shown);
        assert!(has(&open, SETTINGS_NOT_SAVED), "the row is named Settings Not Saved");
        assert!(!has(&open, why), "the technical text stays behind Details");
        let details = centre_of(&open, chrome_controls::status::DETAILS).expect("the row offers Details");
        let acts = drive.click(&shown, details);
        assert!(acts.contains(&Act::ShowDetail(FailureDetail { title: SETTINGS_NOT_SAVED.into(), detail: why.into() })), "Details opens the copyable failure details: {acts:?}");
    }

    #[test]
    fn a_page_whose_save_failed_is_marked_until_a_retry_lands_and_each_retry_shows_while_it_runs_and_counts_when_it_fails() {
        use app_state::document::{SaveEffect, SaveEvent};
        let mut app = listed_app(&["alpha"], &["alpha"]);
        assert!(app.step(AppEvent::Go(Location::Analytics)).applied());
        let written = |effects: &[app_state::app::AppEffect]| effects.iter().find_map(|effect| match effect {
            app_state::app::AppEffect::Layouts(SaveEffect::Write { token, .. }) => Some(*token),
            _ => None,
        }).expect("the pages are written");
        app.step(AppEvent::Pages(PagesEvent::Edit));
        assert_eq!(super::page_actions(&app), crate::frame::PageActions::Arranging { reset: false, dirty: false });
        app.step(AppEvent::Pages(PagesEvent::Remove(app.pages().placements()[0].id)));
        assert_eq!(super::page_actions(&app), crate::frame::PageActions::Arranging { reset: true, dirty: true }, "removing a widget enables Reset and marks the draft unsaved");
        let first = written(&app.step(AppEvent::Pages(PagesEvent::Done)).effects());
        let edited = app.pages().label(app.pages().document().pages.iter().find(|page| page.id == app.pages().document().shown).expect("the shown page")).to_owned();
        let marked = |nodes: &[Node]| nodes.iter().any(|(label, description, ..)| *label == edited && description.as_deref().is_some_and(|text| text.contains(PAGE_NOT_SAVED)));
        app.step(AppEvent::LayoutsWrite(SaveEvent::NotWritten(first, "The drive is full.".into())));
        let mut drive = Drive::new((1400.0, 900.0));
        let failed = { shown_for!(&app, shown); drive.settle(&shown) };
        assert!(has(&failed, PAGES_NOT_SAVED) && has(&failed, TRY_AGAIN), "the failure shows by name with Try Again");
        assert!(marked(&failed), "the edited page says it is not saved");
        let retry = { shown_for!(&app, shown); let again = centre_of(&failed, TRY_AGAIN).expect("Try Again"); drive.click(&shown, again) };
        assert!(retry.contains(&Act::app(AppEvent::LayoutsWrite(SaveEvent::Retry))), "Try Again writes the pages again");
        let second = written(&app.step(AppEvent::LayoutsWrite(SaveEvent::Retry)).effects());
        let retrying = { shown_for!(&app, shown); drive.settle(&shown) };
        assert!(has(&retrying, SAVING_PAGES_AGAIN) && !has(&retrying, TRY_AGAIN), "a retry in flight says so in the same place");
        assert!(marked(&retrying), "and the page stays marked until the write lands");
        app.step(AppEvent::LayoutsWrite(SaveEvent::NotWritten(second, "The drive is full.".into())));
        let again = { shown_for!(&app, shown); drive.settle(&shown) };
        assert!(has(&again, &format!("{PAGES_NOT_SAVED}, 2 Tries")), "a retry that fails counts its tries: {again:?}");
        let third = written(&app.step(AppEvent::LayoutsWrite(SaveEvent::Retry)).effects());
        app.step(AppEvent::LayoutsWrite(SaveEvent::Written(third)));
        let saved = { shown_for!(&app, shown); drive.settle(&shown) };
        assert!(!saved.iter().any(|(label, ..)| label.starts_with(PAGES_NOT_SAVED)) && !has(&saved, SAVING_PAGES_AGAIN) && !marked(&saved), "a write that lands clears the line and the mark");
    }

    #[test]
    fn a_search_that_finds_nothing_names_itself_and_offers_to_clear_it_and_an_empty_folder_says_where_recordings_go() {
        let empty = listed_app(&[], &[]);
        shown_for!(&empty, shown);
        let mut drive = Drive::new((1200.0, 900.0));
        let archive = centre_of(&drive.settle(&shown), LIBRARY).unwrap();
        drive.click(&shown, archive);
        let nothing = drive.settle(&shown);
        let note = nothing.iter().find(|(label, ..)| label == EMPTY_FOLDER).expect("an empty folder says so");
        assert_eq!(note.1.as_deref(), Some(saved_in(std::path::Path::new("/recordings")).as_str()), "and where recordings will appear");
        let app = listed_app(&["charlie"], &[]);
        shown_for!(&app, shown);
        let mut drive = Drive::new((1200.0, 900.0));
        let archive = centre_of(&drive.settle(&shown), LIBRARY).expect("open the archive");
        drive.click(&shown, archive);
        drive.search.push_str("zzz");
        let none = drive.settle(&shown);
        assert!(has(&none, NO_MATCHING_RECORDINGS) && !has(&none, EMPTY_FOLDER), "a search that finds nothing names itself, never the folder: {none:?}");
        let clear = centre_of(&none, CLEAR_SEARCH).expect("the search field offers Clear Search");
        drive.click(&shown, clear);
        drive.settle(&shown);
        assert!(drive.search.is_empty(), "and Clear Search empties it");
        assert!(has(&drive.settle(&shown), &shown_campaign("charlie")), "bringing the list back");
    }

    #[test]
    fn page_actions_open_when_the_last_page_is_out_of_view() {
        use crate::frame::{Ctl, input::id_of};
        use app_state::pages::PagesEvent;
        let mut app = listed_app(&["alpha"], &["alpha"]);
        app.step(AppEvent::Go(Location::Analytics));
        for _ in 0..20 {
            app.step(AppEvent::Pages(PagesEvent::AddPage));
            app.step(AppEvent::Pages(PagesEvent::Back));
        }
        shown_for!(&app, shown);
        let mut drive = Drive::new((1200.0, 720.0));
        drive.settle(&shown);
        let pages = &app.pages().document().pages;
        assert!(drive.ctx.read_response(id_of(Ctl::Page(pages.len() - 1))).is_none());
        let pos = drive.ctx.read_response(id_of(Ctl::Page(0))).expect("first page").rect.center();
        let secondary = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE };
        drive.run(&shown, vec![egui::Event::PointerMoved(pos), secondary(true)]);
        drive.run(&shown, vec![secondary(false)]);
        let rename = centre_of(&drive.settle(&shown), crate::arrange::RENAME).expect("the visible page offers Rename");
        let acts = drive.click(&shown, rename);
        assert!(acts.contains(&Act::app(AppEvent::Pages(PagesEvent::BeginRename(pages[0].id.clone())))));
    }

    #[test]
    fn the_first_tab_after_a_page_opens_reaches_its_first_widget_and_the_page_list_is_one_stop_walked_with_arrows() {
        use crate::frame::{Ctl, input::{id_of, widget_stop_id}};
        let mut app = listed_app(&["alpha"], &["alpha"]);
        assert!(app.step(AppEvent::Go(Location::Analytics)).applied());
        let placements: Vec<_> = app.pages().placements().iter().take(2).map(|placement| placement.id).collect();
        let spot = |placement, x: f32| crate::arrange::Spot { placement, title: format!("Widget {}", placement.0), rect: egui::Rect::from_min_size(egui::pos2(x, 220.0), egui::vec2(380.0, 260.0)), controls: Default::default(), table: None, drilled: None, held: Vec::new(), drawn_view: None, sibling: None };
        let spots = [spot(placements[0], 320.0), spot(placements[1], 720.0)];
        let (unavailable, refused) = (BTreeMap::new(), crate::settings_page::DraftRefused::default());
        let (game, mods) = (crate::map_settings::GameSettings::default(), crate::map_mods::Mods::default());
        let shown = Shown { spots: &spots, ..empty_shown(&app, &unavailable, &refused, crate::map_gear::Inputs { game: &game, countries: &[], mods: &mods, visual_notes: Vec::new() }) };
        let mut drive = Drive::new((1400.0, 900.0));
        drive.settle(&shown);
        let tabs = |drive: &mut Drive| drive.run(&shown, vec![key(egui::Key::Tab)]).0;
        let focused = |drive: &Drive| drive.ctx.memory(|memory| memory.focused());
        let mut pressed = 0;
        let mut into = Vec::new();
        while pressed < 4 && focused(&drive) != Some(widget_stop_id(placements[0])) {
            into.extend(tabs(&mut drive));
            drive.settle(&shown);
            pressed += 1;
        }
        assert_eq!(focused(&drive), Some(widget_stop_id(placements[0])), "within four Tabs from launch the keyboard is on the first widget");
        assert_eq!(pressed, 1, "the first Tab after the page opens goes straight to it");
        assert!(into.contains(&Act::KeysInto { into: app_state::input::Surface::Widget(placements[0]), back: false }), "and keys go into that widget: {into:?}");
        let pages = drive.frame.laid.as_ref().map_or(0, |laid| laid.controls().filter(|(_, ctl, ..)| matches!(ctl, Ctl::Page(_))).count());
        assert!(pages >= 3, "the test needs several pages: {pages}");
        drive.ctx.memory_mut(|memory| memory.request_focus(id_of(Ctl::Page(0))));
        drive.settle(&shown);
        tabs(&mut drive);
        drive.settle(&shown);
        let after = focused(&drive);
        assert!((0..pages).all(|at| after != Some(id_of(Ctl::Page(at)))), "Tab leaves the page list in one press: {after:?}");
        drive.ctx.memory_mut(|memory| memory.request_focus(id_of(Ctl::Page(0))));
        drive.settle(&shown);
        drive.run(&shown, vec![key(egui::Key::ArrowDown)]);
        drive.settle(&shown);
        assert_eq!(focused(&drive), Some(id_of(Ctl::Page(1))), "ArrowDown walks to the next page");
        drive.run(&shown, vec![key(egui::Key::End)]);
        drive.settle(&shown);
        assert_eq!(focused(&drive), Some(id_of(Ctl::Page(pages - 1))), "End to the last");
        let ctrl_f6 = egui::Event::Key { key: egui::Key::F6, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::CTRL };
        drive.run(&shown, vec![ctrl_f6]);
        drive.settle(&shown);
        let bar = drive.frame.laid.as_ref().map(|laid| crate::frame::input::egui_rect(laid.bar)).expect("the bar");
        let at = focused(&drive).and_then(|id| drive.ctx.read_response(id)).map(|response| response.rect.center());
        assert!(at.is_some_and(|at| bar.contains(at)), "Ctrl+F6 moves from the sidebar to the title bar: {at:?}");
    }

    #[test]
    fn history_labels_are_title_case() {
        let branch = |id, main, fork| Branch { id, player_slot: None, extent: playback_clock::Extent { first: 0, last: 10_000 }, gaps: Vec::new(), fork, joins: Vec::new(), main };
        let hour = widget_core::date::first_hour_of_month(1939, 4).expect("an hour") + 13 * 24;
        let labels = history_labels(&[branch(0, true, None), branch(1, false, Some(hour))]);
        assert_eq!(labels.get(&0).map(String::as_str), Some("Main History"));
        assert_eq!(labels.get(&1).map(String::as_str), Some("Left Behind 14 Apr 1939"));
        assert_eq!(loaded_a_save(hour), "14 Apr 1939 · Loaded A Save", "a load on the timeline reads as the calendar's legend");
    }

    #[test]
    fn below_1000_px_the_sidebar_opens_over_the_page_and_closes_by_its_button_the_scrim_and_escape() {
        let app = listed_app(&[], &["alpha"]);
        shown_for!(&app, shown);
        let mut drive = Drive::new((800.0, 700.0));
        let nodes = drive.settle(&shown);
        assert!(!has(&nodes, SETTINGS), "the sidebar starts hidden below 1,000 px even when the setting shows it");
        let open = centre_of(&nodes, crate::frame::input::OPEN_SIDEBAR).expect("the sidebar button offers Open Sidebar");
        assert!(drive.click(&shown, open).is_empty(), "opening it changes no setting");
        let over = drive.settle(&shown);
        assert!(has(&over, SETTINGS) && drive.frame.laid.as_ref().is_some_and(|laid| laid.scrim.is_some()), "it lies over the page on a scrim");
        assert!(drive.ctx.memory(|memory| memory.focused()).is_some_and(|id| id != crate::frame::input::id_of(crate::frame::Ctl::Collapse)), "focus moves into the sidebar");
        drive.click(&shown, egui::pos2(700.0, 400.0));
        let closed = drive.settle(&shown);
        assert!(!has(&closed, SETTINGS), "a click on the scrim closes it");
        assert_eq!(drive.ctx.memory(|memory| memory.focused()), Some(crate::frame::input::id_of(crate::frame::Ctl::Collapse)), "and focus returns to the sidebar button");
        let open = centre_of(&closed, crate::frame::input::OPEN_SIDEBAR).expect("Open Sidebar again");
        drive.click(&shown, open);
        drive.settle(&shown);
        drive.run(&shown, vec![key(egui::Key::Escape)]);
        assert!(!has(&drive.settle(&shown), SETTINGS), "Escape closes it");
        let open = centre_of(&drive.settle(&shown), crate::frame::input::OPEN_SIDEBAR).expect("Open Sidebar again");
        drive.click(&shown, open);
        let close = centre_of(&drive.settle(&shown), crate::frame::input::CLOSE_SIDEBAR).expect("the button now reads Close Sidebar");
        drive.click(&shown, close);
        assert!(!has(&drive.settle(&shown), SETTINGS), "the sidebar button closes it");

        let app = listed_app(&["alpha"], &["alpha", "bravo"]);
        shown_for!(&app, shown);
        let open = centre_of(&drive.settle(&shown), crate::frame::input::OPEN_SIDEBAR).unwrap();
        drive.click(&shown, open);
        let archive = centre_of(&drive.settle(&shown), LIBRARY).unwrap();
        drive.click(&shown, archive);
        assert!(has(&drive.settle(&shown), SEARCH));
        drive.run(&shown, vec![key(egui::Key::Escape)]);
        assert!(!has(&drive.settle(&shown), SETTINGS));
        drive.size = (1200.0, 700.0);
        assert!(has(&drive.settle(&shown), ANALYTICS), "dismissing the archive restores navigation when the sidebar docks again");
    }

    #[test]
    fn a_page_row_dragged_below_another_moves_the_page_there() {
        let app = listed_app(&["charlie"], &[]);
        shown_for!(&app, shown);
        let labels: Vec<String> = app.pages().document().pages.iter().map(|page| app.pages().label(page).to_owned()).collect();
        assert!(labels.len() >= 3, "the default pages: {labels:?}");
        let mut drive = Drive::new((1200.0, 1200.0));
        let nodes = drive.settle(&shown);
        let (first, third) = (centre_of(&nodes, &labels[0]).expect("the first page row"), centre_of(&nodes, &labels[2]).expect("the third page row"));
        let below = third + egui::vec2(0.0, 2.0);
        let press = |at, pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let mut acts = Vec::new();
        for events in [vec![egui::Event::PointerMoved(first), press(first, true)], vec![egui::Event::PointerMoved(first + egui::vec2(0.0, 12.0))], vec![egui::Event::PointerMoved(below)], vec![press(below, false)]] {
            acts.extend(drive.run(&shown, events).0);
        }
        let first_page = app.pages().document().pages[0].id.clone();
        assert_eq!(acts, [Act::app(AppEvent::Pages(PagesEvent::MovePage(first_page, app_state::pages::Shift::To(2))))], "the first page dropped just below the third lands third");
    }

    #[test]
    fn a_hidden_sidebar_peeks_on_edge_hover_and_closes_after_its_delay() {
        let mut app = test_app(232);
        let mut settings = app.settings().value().clone();
        settings.sidebar.shown = false;
        assert!(app.step(AppEvent::Settings(settings)).applied());
        shown_for!(&app, shown);
        let mut drive = Drive::new((1000.0, 700.0));
        let at = |drive: &mut Drive, pointer: egui::Pos2, wait: f64| {
            drive.time += wait;
            drive.run(&shown, vec![egui::Event::PointerMoved(pointer)]);
            let (_, nodes) = drive.run(&shown, Vec::new());
            (drive.frame.laid.as_ref().is_some_and(|laid| laid.peeking), has(&nodes, SETTINGS))
        };
        assert_eq!(at(&mut drive, egui::pos2(600.0, 300.0), 0.0), (false, false), "away from the edge a hidden sidebar stays hidden");
        let edge = egui::pos2(1.0, 300.0);
        let press = |pressed| egui::Event::PointerButton { pos: edge, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        drive.run(&shown, vec![egui::Event::PointerMoved(edge), press(true)]);
        drive.size.0 = 1290.0;
        assert_eq!(at(&mut drive, edge, 0.0), (false, false), "dragging the window to the edge cannot open the sidebar");
        drive.run(&shown, vec![press(false)]);
        assert_eq!(at(&mut drive, edge, 0.0), (false, false), "releasing a snapped window leaves the sidebar hidden");
        at(&mut drive, egui::pos2(600.0, 300.0), 0.0);
        assert_eq!(at(&mut drive, egui::pos2(1.0, 300.0), 0.0), (true, true), "on the edge it peeks");
        assert_eq!(at(&mut drive, egui::pos2(600.0, 300.0), 0.0), (true, true), "it waits a moment after the pointer leaves");
        let delay = f64::from(drive.kit.c.peek_close_ms) / 1000.0 + 0.1;
        assert_eq!(at(&mut drive, egui::pos2(600.0, 300.0), delay), (false, false), "then it closes");
    }

    #[test]
    fn the_timeline_scrubs_steps_from_the_keyboard_and_reads_its_date_and_gaps() {
        let mut app = listed_app(&["charlie"], &[]);
        assert!(app.step(AppEvent::Playback(PlaybackEvent::Seek(5))).applied());
        assert!(app.sample().is_some(), "the shown campaign has a playhead");
        shown_for!(&app, shown);
        let mut drive = Drive::new((1400.0, 800.0));
        let nodes = drive.settle(&shown);
        let slider = nodes.iter().find(|(label, .., role)| label == TIMELINE && *role == egui::accesskit::Role::Slider).expect("the timeline is a slider");
        let at = slider.2.expect("the timeline has bounds");
        let line = drive.frame.laid.as_ref().and_then(|laid| laid.line).expect("a timeline under the bar");
        let start = egui::pos2(line.x0 + line.width() * 0.8, at.y + drive.kit.c.line_base_y * 0.5);
        let press = |at, pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let (down, _) = drive.run(&shown, vec![egui::Event::PointerMoved(start), press(start, true)]);
        let (moved, _) = drive.run(&shown, vec![egui::Event::PointerMoved(start - egui::vec2(200.0, 0.0))]);
        let (up, _) = drive.run(&shown, vec![press(start - egui::vec2(200.0, 0.0), false)]);
        let all: Vec<Act> = down.into_iter().chain(moved).chain(up).collect();
        let scrubs: Vec<&PlaybackEvent> = all
            .iter()
            .filter_map(|act| match act {
                Act::App(event) => match event.as_ref() {
                    AppEvent::Playback(event) => Some(event),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        assert!(matches!(scrubs.first(), Some(PlaybackEvent::ScrubBegin(_))), "a press on the track begins a scrub: {scrubs:?}");
        assert!(scrubs.iter().any(|event| matches!(event, PlaybackEvent::ScrubMove(_))), "a drag moves it");
        assert!(matches!(scrubs.last(), Some(PlaybackEvent::ScrubEnd)), "and a release ends it");
        let near = egui::pos2(at.x + 2.0, line.y0 + drive.kit.c.line_base_y);
        let (down, _) = drive.run(&shown, vec![egui::Event::PointerMoved(near), press(near, true)]);
        let [Act::App(event)] = &down[..] else { panic!("a press beside the playhead starts immediately: {down:?}") };
        let AppEvent::Playback(PlaybackEvent::ScrubBegin(from)) = event.as_ref() else { panic!("{event:?}") };
        assert!(*from > 5.0, "pressing beside the playhead seeks there, even within a few pixels");
        let next = near + egui::vec2(1.0, 0.0);
        let (moved, _) = drive.run(&shown, vec![egui::Event::PointerMoved(next)]);
        assert!(moved.iter().any(|act| matches!(act, Act::App(event) if matches!(event.as_ref(), AppEvent::Playback(PlaybackEvent::ScrubMove(to)) if to > from))), "even a one-pixel move must scrub: {moved:?}");
        drive.time += 3.0;
        drive.run(&shown, vec![]);
        let (up, _) = drive.run(&shown, vec![press(next, false)]);
        assert_eq!(up.last(), Some(&Act::app(AppEvent::Playback(PlaybackEvent::ScrubEnd))), "a long press still commits the scrub");
        let (keys, _) = drive.run(&shown, [egui::Key::ArrowLeft, egui::Key::ArrowRight, egui::Key::PageDown, egui::Key::PageUp, egui::Key::Home, egui::Key::End].into_iter().map(key).collect());
        let extent = app.playback().extent().expect("an open extent");
        assert_eq!(
            keys,
            [
                Act::app(AppEvent::Playback(PlaybackEvent::Step(app_state::playback::Step::HourBack))),
                Act::app(AppEvent::Playback(PlaybackEvent::Step(app_state::playback::Step::HourOn))),
                Act::app(AppEvent::Playback(PlaybackEvent::Step(app_state::playback::Step::DayBack))),
                Act::app(AppEvent::Playback(PlaybackEvent::Step(app_state::playback::Step::DayOn))),
                Act::app(AppEvent::Playback(PlaybackEvent::Seek(extent.first))),
                Act::app(AppEvent::Playback(PlaybackEvent::Seek(extent.last))),
            ],
            "the focused timeline steps by hour and day and jumps to either end"
        );
        let chip = nodes.iter().find(|(label, ..)| label == crate::frame::input::SHOW_PLAYHEAD).expect("the playhead chip is a button that opens the calendar");
        assert!(chip.2.is_some());
        assert!(!has(&nodes, "Previous Hour") && !has(&nodes, "Next Hour"), "there are no hour arrows");
    }

    #[test]
    fn page_scroll_preserves_target_across_consecutive_zero_dt_frames_and_settles() {
        let mut entry = widget_core::list::SmoothScroll::default();
        let eps = scene_style::scroll_eps(1.0);
        let (desired, mut moving) = step_page_scroll(&mut entry, 1000.0, (None, 120.0, 0.0), (0.0, false, eps));
        assert_eq!((desired, moving), (Some(0.0), true));
        sync_page_scroll(&mut entry, 0.0, 1000.0, desired, &mut moving);
        assert_eq!((entry.current, entry.target, moving), (0.0, 120.0, true));

        let (desired, mut moving) = step_page_scroll(&mut entry, 1000.0, (None, 0.0, 0.0), (0.0, false, eps));
        assert_eq!((desired, moving), (Some(0.0), true));
        sync_page_scroll(&mut entry, 0.0, 1000.0, desired, &mut moving);
        assert_eq!((entry.current, entry.target, moving), (0.0, 120.0, true));

        for _ in 0..45 {
            let (desired, mut m) = step_page_scroll(&mut entry, 1000.0, (None, 0.0, 0.0), (1.0 / 60.0, false, eps));
            let offset = desired.unwrap_or(entry.current);
            sync_page_scroll(&mut entry, offset, 1000.0, desired, &mut m);
            moving = m;
        }
        assert_eq!((entry.current, entry.target, moving), (120.0, 120.0, false));
    }
}

fn step_page_scroll(
    entry: &mut widget_core::list::SmoothScroll,
    max_scroll: f32,
    (scroll_to, scroll_by, scroll_direct): (Option<f32>, f32, f32),
    (dt, reduced, eps): (f32, bool, f32),
) -> (Option<f32>, bool) {
    let mut forced = false;
    if let Some(to) = scroll_to {
        entry.jump(to, max_scroll);
        forced = true;
    }
    if scroll_by != 0.0 {
        entry.add_smooth(scroll_by, max_scroll);
        forced = true;
    }
    if scroll_direct != 0.0 {
        entry.add_direct(scroll_direct, max_scroll);
        forced = true;
    }
    if entry.tick(dt, max_scroll, reduced, eps) {
        forced = true;
    }
    let moving = entry.moving();
    ((forced || moving).then_some(entry.current), moving)
}

fn sync_page_scroll(
    entry: &mut widget_core::list::SmoothScroll,
    offset: f32,
    max_scroll: f32,
    desired: Option<f32>,
    page_moving: &mut bool,
) {
    if desired.is_none() || (offset - entry.current).abs() > scene_style::scroll_drift_eps() {
        entry.jump(offset, max_scroll);
        *page_moving = false;
    }
}

pub const POPOUT_BAR: &str = "Pop-Out Map Bar";

fn popout_bar(ctx: &egui::Context, kit: &Kit, shown: &PopOutShown<'_>, screen: egui::Rect, acts: &mut Vec<Act>) -> egui::Rect {
    use crate::menu::{Look, build};
    use app_state::map::PopOutEvent;
    let floating = kit.floating().compact();
    let c = floating.c;
    let surface = crate::menu::Surface {
        id: egui::Id::new("pop-out bar"),
        label: POPOUT_BAR,
        order: egui::Order::Middle,
        padding: egui::Vec2::ZERO,
        width: Some(screen.width()),
        min_width: screen.width(),
        max_height: None,
        interactable: true,
        scrim: false,
        radius: None,
        material: scene_style::FloatingSurface::Menu,
        elevation: Some(scene_style::ElevationRole::Chrome),
    };
    let scope = kit_ui::PopoverScope::opened(false, kit_ui::keyboard_led(ctx));
    let hosted = crate::menu::surface(ctx, &floating, &surface, scope, 1.0, |_| screen.min, |m| {
        let caption = taffy::Style { padding: build::pad(c.bar_pad_left, c.widget_menu_pad), ..build::row(c.button_gap) };
        let (grab, ()) = m.hit(egui::Id::new("pop-out bar caption"), Look::Bare, egui::Sense::click_and_drag(), caption, |m, _| {
            if let Some(flag) = &shown.flag {
                m.flag(flag.clone(), c.campaign_flag_width, c.campaign_flag_height);
            }
            m.said(crate::map::POPOUT_TITLE, TypeRole::BodyStrong, c.overlay_ink, egui::accesskit::Role::Label);
            m.filler();
            let button = |m: &mut crate::menu::Menu<'_>, key: &str, icon: crate::icons::Icon, label: &str| m.icon_button(egui::Id::new(("pop-out bar", key)), icon, label, false, chrome_controls::Availability::Open).clicked();
            if button(m, "monitor", crate::icons::Icon::Monitor, crate::map::NEXT_MONITOR) {
                acts.push(Act::app(AppEvent::PopOut(PopOutEvent::NextMonitor)));
            }
            if m.icon_button_cued(egui::Id::new(("pop-out bar", "full")), crate::icons::Icon::Expand, crate::frame::input::FULL_SCREEN, shown.pane_cut.as_deref()).clicked() {
                acts.push(Act::Window(WindowAsk::FullScreen(true)));
            }
            if button(m, "back", crate::icons::Icon::External, crate::map::BRING_BACK) {
                acts.push(Act::app(AppEvent::PopOut(PopOutEvent::Close)));
            }
            m.space_x(c.button_gap);
            if button(m, "minimise", crate::icons::Icon::WindowMinimise, crate::frame::input::MINIMISE) {
                acts.push(Act::Window(WindowAsk::Minimise));
            }
            let (icon, label, ask) = if shown.maximised { (crate::icons::Icon::WindowRestore, crate::frame::input::RESTORE, WindowAsk::Restore) } else { (crate::icons::Icon::WindowMaximise, crate::frame::input::MAXIMISE, WindowAsk::Maximise) };
            if button(m, "maximise", icon, label) {
                acts.push(Act::Window(ask));
            }
            if m.icon_button(egui::Id::new(("pop-out bar", "close")), crate::icons::Icon::Close, crate::frame::input::CLOSE_WINDOW, true, chrome_controls::Availability::Open).clicked() {
                acts.push(Act::app(AppEvent::PopOut(PopOutEvent::Close)));
            }
        });
        crate::frame::input::caption_action(&grab, shown.maximised, acts);
    });
    hosted.rect
}

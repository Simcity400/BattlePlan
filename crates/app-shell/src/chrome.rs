use app_state::app::{App, AppEvent, Location};
use app_state::layout::PageId;
use app_state::library::{LibraryEvent, Listing};
use app_state::pages::PagesEvent;
use app_state::playback::{PlaybackEvent, Speed, Step};
use app_state::session::{Campaign, CampaignEvent, Notice, Role};
use dashboard_engine::Progress;
use egui::{Align, Layout, RichText};
use scene_style::{ColourRole, FamilyStyles, Tokens};

use crate::style::{Metrics, colour};

pub const SEARCH: &str = "Find a campaign";
pub const TIMELINE: &str = "Campaign timeline";
pub const NO_CAMPAIGN: &str = "No campaign open";
pub const NO_CAMPAIGN_DETAIL: &str = "Choose a campaign from the library in the sidebar to explore it hour by hour.";
pub const OPENING: &str = "Opening the campaign";
pub const OPENING_DETAIL: &str = "The map appears here as soon as it’s ready.";
pub const TRY_AGAIN: &str = "Try again";
pub const NO_LIBRARY: &str = "No recordings folder is chosen. Start BattlePlan with --library <folder>; the folder setting isn’t built yet.";
pub const PREPARING: &str = "Preparing this campaign’s data in the background";

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    App(AppEvent),
    RetryMap,
    PickFolder(crate::settings_page::Folder),
    Dismiss(usize),
}

pub struct Shown<'a> {
    pub app: &'a App,
    pub notices: &'a [String],
    pub map: Option<&'a app_state::map::MapView>,
    pub bake: Option<&'a crate::bake::State>,
    pub progress: Option<Progress>,
    pub map_refused: Option<&'a str>,
    pub grid_height: f32,
    pub semantics: &'a [crate::access::Frame],
}

#[derive(Clone, Debug, PartialEq)]
pub struct A11y {
    pub depth: usize,
    pub role: String,
    pub label: Option<String>,
    pub value: Option<String>,
    pub bounds: Option<egui::Rect>,
}

pub struct Out {
    pub acts: Vec<Act>,
    pub scroll: f32,
    pub repaint: Option<f64>,
    pub central: egui::Rect,
    pub search_focused: bool,
    pub platform: egui::PlatformOutput,
}

pub struct Chrome {
    ctx: egui::Context,
    renderer: egui_wgpu::Renderer,
    time: f64,
    search: String,
    focus_search: bool,
    drafts: std::collections::BTreeMap<crate::settings_page::Folder, String>,
    scroll_by: f32,
    metrics: Metrics,
    tokens: Tokens,
    tree: std::collections::BTreeMap<egui::accesskit::NodeId, (A11y, Vec<egui::accesskit::NodeId>)>,
    root: Option<egui::accesskit::NodeId>,
    painting: Option<(Vec<egui::ClippedPrimitive>, egui_wgpu::ScreenDescriptor)>,
    textures: egui::TexturesDelta,
}

fn search_id() -> egui::Id {
    egui::Id::new("battleplan search")
}

impl Chrome {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, tokens: &Tokens, styles: &FamilyStyles) -> Self {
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
            metrics: Metrics::of(tokens, styles),
            tokens: tokens.clone(),
            tree: Default::default(),
            root: None,
            painting: None,
            textures: Default::default(),
        };
        chrome.restyle(tokens, styles);
        chrome
    }

    pub fn restyle(&mut self, tokens: &Tokens, styles: &FamilyStyles) {
        let style = crate::style::egui_style(tokens, styles);
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            self.ctx.set_style_of(theme, style.clone());
        }
        self.ctx.set_theme(if tokens.mode == scene_style::Mode::Dark { egui::Theme::Dark } else { egui::Theme::Light });
        self.metrics = Metrics::of(tokens, styles);
        self.tokens = tokens.clone();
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
        let named = |node: &&A11y| node.label.as_deref() == Some(label) && node.bounds.is_some();
        tree.iter().filter(named).find(|node| node.role != "Label").or_else(|| tree.iter().find(named)).and_then(|node| node.bounds).map(|bounds| bounds.center())
    }

    pub fn tree(&self) -> Vec<A11y> {
        let mut out = Vec::new();
        let mut stack: Vec<(egui::accesskit::NodeId, usize)> = self.root.into_iter().map(|root| (root, 0)).collect();
        while let Some((id, depth)) = stack.pop() {
            let Some((node, children)) = self.tree.get(&id) else { continue };
            out.push(A11y { depth, ..node.clone() });
            stack.extend(children.iter().rev().map(|child| (*child, depth + 1)));
        }
        out
    }

    pub fn run(&mut self, shown: &Shown<'_>, events: Vec<egui::Event>, size: [u32; 2], pixels_per_point: f32, dt: f64, focused: bool) -> Out {
        self.time += dt;
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32) / pixels_per_point);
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
        let (metrics, tokens) = (self.metrics, self.tokens.clone());
        let search = &mut self.search;
        let drafts = &mut self.drafts;
        let scroll_by = std::mem::take(&mut self.scroll_by);
        let mut scroll = 0.0;
        let output = self.ctx.run_ui(raw, |ui| {
            title(ui, shown, &metrics);
            if shown.app.settings().value().sidebar.shown {
                let width = f32::from(shown.app.settings().value().sidebar.width);
                egui::Panel::left("sidebar").exact_size(width).resizable(false).show(ui, |ui| match shown.app.location() {
                    Location::Settings(_) => crate::settings_page::nav(ui, shown.app, &mut acts),
                    Location::Map | Location::Analytics => sidebar(ui, shown, search, &mut acts),
                });
            }
            egui::Panel::top("transport").exact_size(metrics.bar).show(ui, |ui| transport(ui, shown, &mut acts));
            let response = egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| match shown.app.location() {
                Location::Settings(section) => crate::settings_page::page(ui, shown.app, section, drafts, &mut acts),
                Location::Analytics if shown.app.campaigns().shown().is_some() => {
                    scroll = grid(ui, shown.grid_height, scroll_by);
                    crate::access::join(ui, shown.semantics);
                }
                Location::Map | Location::Analytics => page(ui, shown, &mut acts),
            });
            central = response.response.rect;
            notices(ui.ctx(), central, shown, &tokens, &mut acts);
            crate::settings_page::prompt(ui.ctx(), shown.app, &mut acts);
        });
        let search_focused = self.ctx.memory(|memory| memory.has_focus(search_id()));
        if let Some(update) = &output.platform_output.accesskit_update {
            if let Some(tree) = &update.tree {
                self.root = Some(tree.root);
                let live: std::collections::BTreeSet<_> = update.nodes.iter().map(|(id, _)| *id).collect();
                self.tree.retain(|id, _| live.contains(id));
            }
            for (id, node) in &update.nodes {
                let bounds = node.bounds().map(|b| egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32)));
                let shown = A11y { depth: 0, role: format!("{:?}", node.role()), label: node.label().map(str::to_owned), value: node.value().map(str::to_owned), bounds };
                self.tree.insert(*id, (shown, node.children().to_vec()));
            }
        }
        let primitives = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        self.textures.append(output.textures_delta);
        self.painting = Some((primitives, egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point: output.pixels_per_point }));
        let repaint = output.viewport_output.get(&egui::ViewportId::ROOT).map(|root| root.repaint_delay).filter(|delay| *delay < std::time::Duration::MAX).map(|delay| delay.as_secs_f64());
        Out { acts, scroll, central, search_focused, repaint, platform: output.platform_output }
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

fn title(ui: &mut egui::Ui, shown: &Shown<'_>, metrics: &Metrics) {
    egui::Panel::top("title").exact_size(metrics.bar).show(ui, |ui| {
        ui.horizontal_centered(|ui| {
            ui.heading(app_name());
            if let Some(name) = recording_name(shown.app) {
                ui.separator();
                ui.label(name);
            }
        });
    });
}

pub fn app_name() -> &'static str {
    "BattlePlan"
}

fn sidebar(ui: &mut egui::Ui, shown: &Shown<'_>, search: &mut String, acts: &mut Vec<Act>) {
    let app = shown.app;
    ui.add_space(ui.spacing().item_spacing.y);
    if ui.selectable_label(app.location() == Location::Map, "Campaign map").clicked() {
        acts.push(Act::App(AppEvent::Go(Location::Map)));
    }
    if ui.selectable_label(false, "Settings").clicked() {
        acts.push(Act::App(AppEvent::Go(Location::Settings(app_state::app::Section::Folders))));
    }
    ui.separator();
    ui.label(RichText::new("Analytics").small().weak());
    let document = app.pages().document();
    for page in &document.pages {
        let on = app.location() == Location::Analytics && document.shown == page.id;
        if ui.selectable_label(on, &page.label).clicked() {
            acts.push(Act::App(AppEvent::Go(Location::Analytics)));
            if document.shown != page.id {
                acts.push(Act::App(AppEvent::Pages(PagesEvent::Show(PageId(page.id.0.clone())))));
            }
        }
    }
    ui.separator();
    campaigns(ui, app, acts);
    ui.separator();
    ui.label(RichText::new("Library").small().weak());
    let field = ui.add(egui::TextEdit::singleline(search).id(search_id()).hint_text(SEARCH));
    field.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, SEARCH));
    let entered = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
    let query = search.trim().to_lowercase();
    let (entries, problem) = match app.library().state() {
        Listing::NoFolder => (&[][..], Some(NO_LIBRARY.to_owned())),
        Listing::Reading { entries, .. } | Listing::Listed { entries, .. } => (entries.as_slice(), None),
        Listing::Failed { entries, why, .. } => (entries.as_slice(), Some(why.clone())),
    };
    if let Some(problem) = problem {
        ui.label(RichText::new(problem).weak());
        if matches!(app.library().state(), Listing::Failed { .. }) && ui.button(TRY_AGAIN).clicked() {
            acts.push(Act::App(AppEvent::Library(LibraryEvent::Retry)));
        }
    }
    let matching: Vec<_> = entries.iter().filter(|entry| query.is_empty() || entry.name.to_lowercase().contains(&query)).collect();
    if entered && let [only] = matching.as_slice() {
        acts.push(Act::App(AppEvent::Load(only.path.clone())));
    }
    egui::ScrollArea::vertical().id_salt("library").show(ui, |ui| {
        for entry in matching {
            let held = app.campaigns().holding(&entry.path).is_some();
            if ui.selectable_label(held, &entry.name).on_hover_text(entry.path.display().to_string()).clicked() {
                acts.push(Act::App(AppEvent::Load(entry.path.clone())));
            }
        }
    });
}

fn campaigns(ui: &mut egui::Ui, app: &App, acts: &mut Vec<Act>) {
    let shown = app.campaigns().shown_role();
    for (role, slot) in app.campaigns().roles() {
        let name = slot.path().and_then(|path| path.file_stem()).map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        ui.horizontal(|ui| {
            let label = match slot.state() {
                Campaign::Opening { .. } => format!("{name} · opening…"),
                Campaign::Failed { .. } => format!("{name} · couldn’t open"),
                Campaign::Open { recording, .. } => app.notes().value().name(recording).to_owned(),
                Campaign::Empty => name.clone(),
            };
            if ui.selectable_label(shown == Some(role), label).clicked() {
                acts.push(Act::App(AppEvent::Show(role)));
            }
            if matches!(slot.state(), Campaign::Failed { .. }) && ui.small_button(TRY_AGAIN).clicked() {
                acts.push(Act::App(AppEvent::Campaign(role, CampaignEvent::Retry)));
            }
            if ui.small_button("Close").on_hover_text(format!("Close {name}")).clicked() {
                acts.push(Act::App(AppEvent::Campaign(role, CampaignEvent::Close)));
            }
        });
        if let Campaign::Failed { why, .. } = slot.state() {
            ui.label(RichText::new(why).weak());
        }
    }
}

fn transport(ui: &mut egui::Ui, shown: &Shown<'_>, acts: &mut Vec<Act>) {
    let app = shown.app;
    let sample = app.sample();
    let extent = app.playback().extent();
    ui.horizontal_centered(|ui| {
        ui.add_enabled_ui(sample.is_some(), |ui| {
            let (first, last) = extent.map_or((0, 0), |extent| (extent.first, extent.last));
            let hour = sample.map_or(first, |sample| sample.hour());
            let playing = sample.is_some_and(|sample| sample.playing);
            if ui.add_enabled(hour > first, egui::Button::new("◀")).on_hover_text("Previous hour").clicked() {
                acts.push(Act::App(AppEvent::Playback(PlaybackEvent::Step(Step::HourBack))));
            }
            let play = if playing { "Pause" } else { "Play" };
            if ui.add_enabled(playing || hour < last, egui::Button::new(play)).clicked() {
                acts.push(Act::App(AppEvent::Playback(PlaybackEvent::Toggle)));
            }
            if ui.add_enabled(hour < last, egui::Button::new("▶")).on_hover_text("Next hour").clicked() {
                acts.push(Act::App(AppEvent::Playback(PlaybackEvent::Step(Step::HourOn))));
            }
            let current = app.playback().speed();
            egui::ComboBox::from_id_salt("speed").selected_text(current.label()).show_ui(ui, |ui| {
                for speed in Speed::all() {
                    if ui.selectable_label(speed == current, speed.label()).clicked() && speed != current {
                        acts.push(Act::App(AppEvent::Playback(PlaybackEvent::Speed(speed))));
                    }
                }
            });
            let date = sample.map_or_else(|| "No campaign".to_owned(), |sample| widget_core::date::format_date_time(sample.hour()));
            ui.label(RichText::new(date).strong());
            let mut position = sample.map_or(f64::from(first), |sample| sample.position);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let label = ui.label(RichText::new(TIMELINE).weak());
                ui.spacing_mut().slider_width = ui.available_width() - ui.spacing().item_spacing.x;
                let response = ui.add(egui::Slider::new(&mut position, f64::from(first)..=f64::from(last)).show_value(false)).labelled_by(label.id);
                if response.drag_started() {
                    acts.push(Act::App(AppEvent::Playback(PlaybackEvent::ScrubBegin(position))));
                } else if response.drag_stopped() {
                    acts.push(Act::App(AppEvent::Playback(PlaybackEvent::ScrubMove(position))));
                    acts.push(Act::App(AppEvent::Playback(PlaybackEvent::ScrubEnd)));
                } else if response.dragged() && response.changed() {
                    acts.push(Act::App(AppEvent::Playback(PlaybackEvent::ScrubMove(position))));
                } else if response.changed() {
                    acts.push(Act::App(AppEvent::Playback(PlaybackEvent::Seek(position.floor() as i32))));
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

fn notices(ctx: &egui::Context, central: egui::Rect, shown: &Shown<'_>, tokens: &Tokens, acts: &mut Vec<Act>) {
    let app = shown.app;
    let mut lines: Vec<(String, Option<Act>)> = Vec::new();
    if let Some((recording, _)) = app.campaigns().shown() {
        lines.extend(recording.notices.iter().map(|notice| (notice_text(notice), None)));
    }
    for notice in app.notices().shown() {
        lines.push((notice.text(), Some(Act::App(AppEvent::Notice(app_state::notice::NoticeEvent::Dismiss(notice.document))))));
    }
    for (name, why) in [("settings", failed_write(app.settings().state())), ("pages", failed_write(app.layouts().state()))] {
        if let Some(why) = why {
            lines.push((format!("Couldn’t save your {name}: {why}"), None));
        }
    }
    if let app_state::document::Save::Failed { why, .. } = app.notes().state() {
        lines.push((format!("Couldn’t save campaign notes: {why}"), None));
    }
    if app.location() == Location::Analytics {
        match (shown.bake, shown.progress) {
            (Some(crate::bake::State::Refused { why }), _) => lines.push((why.clone(), None)),
            (Some(crate::bake::State::Running { .. } | crate::bake::State::Starting), Some(progress)) => {
                lines.push((format!("{PREPARING}: {:.0}% hourly, {:.0}% daily", progress.hourly() * hundred(), progress.daily() * hundred()), None));
            }
            (Some(crate::bake::State::Running { .. } | crate::bake::State::Starting), None) => lines.push((PREPARING.to_owned(), None)),
            (Some(crate::bake::State::Ended { code: Some(code), .. }), _) if *code != 0 => lines.push((format!("The background bake stopped with status {code}; the widgets show what was prepared."), None)),
            _ => {}
        }
    }
    for (at, notice) in shown.notices.iter().enumerate() {
        lines.push((notice.clone(), Some(Act::Dismiss(at))));
    }
    if lines.is_empty() {
        return;
    }
    let inset = egui::vec2(tokens.space.get(scene_style::SpaceRole::Lg), tokens.space.get(scene_style::SpaceRole::Lg));
    egui::Area::new(egui::Id::new("notices")).order(egui::Order::Foreground).fixed_pos(central.min + inset).show(ctx, |ui| {
        ui.set_max_width(central.width() - inset.x - inset.x);
        egui::Frame::popup(ui.style()).show(ui, |ui| for (text, act) in lines {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(text).color(colour(tokens, ColourRole::TextWarning)));
                if let Some(act) = act
                    && ui.small_button("Dismiss").clicked()
                {
                    acts.push(act);
                }
            });
        });
    });
}

fn hundred() -> f64 {
    100.0
}

fn failed_write<T>(state: &app_state::document::Save<T>) -> Option<&str> {
    match state {
        app_state::document::Save::Failed { why, .. } => Some(why),
        _ => None,
    }
}

fn grid(ui: &mut egui::Ui, height: f32, scroll_by: f32) -> f32 {
    let output = egui::ScrollArea::vertical().id_salt("grid").auto_shrink([false, false]).show(ui, |ui| {
        if scroll_by != 0.0 {
            ui.scroll_with_delta(egui::vec2(0.0, -scroll_by));
        }
        ui.set_min_height(height);
        ui.allocate_space(egui::vec2(ui.available_width(), height));
    });
    output.state.offset.y
}

fn page(ui: &mut egui::Ui, shown: &Shown<'_>, acts: &mut Vec<Act>) {
    let app = shown.app;
    let open = app.campaigns().shown().is_some();
    let message = |ui: &mut egui::Ui, title: &str, detail: &str| {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.spacing().interact_size.y);
            ui.heading(title);
            ui.label(detail);
        });
    };
    let opening = app.campaigns().shown_role().and_then(|role| app.campaigns().slot(role)).is_some_and(|slot| matches!(slot.state(), Campaign::Opening { .. }));
    match app.location() {
        Location::Map => match shown.map {
            Some(app_state::map::MapView::Failed { why, .. }) => {
                message(ui, crate::map::COULD_NOT_OPEN, why);
                ui.vertical_centered(|ui| {
                    if ui.button(TRY_AGAIN).clicked() {
                        acts.push(Act::RetryMap);
                    }
                });
            }
            _ if opening => message(ui, OPENING, OPENING_DETAIL),
            Some(app_state::map::MapView::Creating { .. }) => message(ui, OPENING, OPENING_DETAIL),
            _ if !open => message(ui, NO_CAMPAIGN, NO_CAMPAIGN_DETAIL),
            _ => {
                if let Some(refused) = shown.map_refused {
                    ui.label(RichText::new(refused).weak());
                }
            }
        },
        Location::Analytics if opening => message(ui, OPENING, ""),
        Location::Analytics if !open => message(ui, NO_CAMPAIGN, NO_CAMPAIGN_DETAIL),
        Location::Analytics => {}
        Location::Settings(_) => {}
    }
}

pub fn role_name(role: Role) -> String {
    format!("campaign {}", role.0)
}

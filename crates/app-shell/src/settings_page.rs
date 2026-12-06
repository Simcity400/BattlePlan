use std::collections::BTreeMap;
use std::path::PathBuf;

use app_state::app::{App, AppEvent, Location, Section};
use app_state::document::{Save, SaveEvent};
use app_state::settings::{ChartMotion, FrameRate, Half, Motion, Settings, Theme, ThemeEvent};
use scene_style::{SpaceRole, ThemeKind, TypeRole};

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, MenuItem, Severity, Size};
use crate::icons::Icon;

pub const CHOOSE: &str = "Choose…";
pub const IMPORT_THEME: &str = "Import A Theme…";
pub const EXPORT_THEME: &str = "Export…";
pub const STORE_IMAGE: &str = "Choose An Image…";
pub const NEW_THEME: &str = "New Theme";
pub const EDIT_THEME: &str = "Edit";
pub const DUPLICATE_THEME: &str = "Duplicate";
pub const DELETE_THEME: &str = "Delete";
pub const DELETE_THEME_TITLE: &str = "Delete this theme?";
pub const DELETE_THEME_DETAIL: &str = "It can’t be brought back unless you exported it.";
pub const THEME_ACTIONS: &str = "Theme Actions";
pub const BUILT_IN: &str = "BattlePlan";
pub const WORKING: &str = "Working on the file…";
pub const CANCEL_FILE: &str = "Stop";
pub const SETTINGS: &str = "Settings";
pub const CLOSE_SETTINGS: &str = "Close Settings";
pub const SEARCH_SETTINGS: &str = "Search";
pub const SEARCH_SETTINGS_LABEL: &str = "Search Settings";
pub const NO_SETTINGS_MATCH: &str = "No matching settings.";
pub const DETECT_FOLDERS: &str = "Detect Folders";
pub const EXPORT_ENCODING: &str = "Export";
pub const ENCODER: &str = "Video Encoder";
pub const FFMPEG_PATH: &str = "FFmpeg Location";
pub const ENCODERS_PROBING: &str = "Checking which encoders this computer has…";
pub const WELCOME: &str = "Welcome to BattlePlan. Choose your game and Paradox user folders so flags, portraits and map art can be drawn.";
pub const NONE_CHOSEN: &str = "None Chosen";
pub const FOUND_ON_PATH: &str = "Found On This Computer";
pub const YOURS: &str = "Yours";
pub const CUSTOM: &str = "Custom";
pub const BUILT_IN_GROUP: &str = "Built In";
pub const SIGNATURE: &str = "Signature";
pub const COPY_SUFFIX: &str = "Copy";
pub const MATCH_GAME: &str = "Match The Game Settings";
pub const MATCH_GAME_SCALE: &str = "Match The Game’s Map Scale";
pub const MAP_LAYERS: &str = "Map Layers";
pub const MAP_PARTS: &str = "Map Parts";
pub const MODS_FOR_ART: &str = "Mods Used For Map Art";
pub const NO_CAMPAIGN_OPEN: &str = "No Campaign Open";
pub const COPY_REPORT: &str = "Copy Report";
pub const SUPPORT_REPORT: &str = "Support Report";
pub const DIAGNOSTICS: &str = "Diagnostics";
pub const RESET_PAGES: &str = "Reset Pages";
pub const BUILT_IN_PAGES: &str = "Built-In Pages";
pub const RESET_PAGES_TITLE: &str = "Reset every analytics page?";
pub const RESET_PAGES_DETAIL: &str = "Pages you added and every layout change are removed. This can’t be undone.";
pub const CANCEL: &str = "Cancel";
pub const UNCAPPED: &str = "Uncapped";
pub const FONT_SIZE: &str = "Font Size";
pub const WORD_WRAP: &str = "Word Wrapping";
pub const FRAME_LIMIT: &str = "Frame Rate Limit";
pub const FRAME_LIMIT_HINT: &str = "Use 1–1000, or leave empty for no limit.";
pub const NO_LIMIT: &str = "No Limit";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Folder {
    Game,
    User,
    Recordings,
}

impl Folder {
    pub const ALL: &[Folder] = &[Folder::Game, Folder::User, Folder::Recordings];

    pub fn label(self) -> &'static str {
        match self {
            Folder::Game => "Game Folder",
            Folder::User => "Paradox User Folder",
            Folder::Recordings => "Recordings Folder",
        }
    }

    fn search_id(self) -> &'static str {
        match self {
            Folder::Game => "folders.game",
            Folder::User => "folders.user",
            Folder::Recordings => "folders.recordings",
        }
    }

    pub fn get(self, settings: &Settings) -> Option<&PathBuf> {
        let folders = &settings.folders;
        match self {
            Folder::Game => folders.game.as_ref(),
            Folder::User => folders.user.as_ref(),
            Folder::Recordings => folders.recordings.as_ref(),
        }
    }

    pub fn with(self, settings: &Settings, path: Option<PathBuf>) -> Settings {
        let mut next = settings.clone();
        let folders = &mut next.folders;
        match self {
            Folder::Game => folders.game = path,
            Folder::User => folders.user = path,
            Folder::Recordings => folders.recordings = path,
        }
        next
    }
}

pub const SECTIONS: &[(Section, &str)] = &[(Section::Folders, "Folders"), (Section::Appearance, "Appearance"), (Section::Map, "Map"), (Section::About, "About & Data")];

pub fn section_label(section: Section) -> &'static str {
    SECTIONS.iter().find(|(at, _)| *at == section).map_or("", |(_, label)| *label)
}

fn section_icon(section: Section) -> Icon {
    match section {
        Section::Folders => Icon::Folder,
        Section::Appearance => Icon::Palette,
        Section::Map => Icon::Map,
        Section::About => Icon::Info,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingEntry {
    pub id: &'static str,
    pub section: Section,
    pub title: &'static str,
    pub keywords: &'static str,
}

const ENTRIES: &[SettingEntry] = &[
    SettingEntry { id: "folders.game", section: Section::Folders, title: "Game Folder", keywords: "install steam executable flags art hoi4" },
    SettingEntry { id: "folders.user", section: Section::Folders, title: "Paradox User Folder", keywords: "documents mods dlc user data" },
    SettingEntry { id: "folders.detect", section: Section::Folders, title: DETECT_FOLDERS, keywords: "auto locate scan steam" },
    SettingEntry { id: "folders.recordings", section: Section::Folders, title: "Recordings Folder", keywords: "library replays campaigns" },
    SettingEntry { id: "appearance.scheme", section: Section::Appearance, title: "Colour Scheme", keywords: "dark light system mode color" },
    SettingEntry { id: "appearance.themes", section: Section::Appearance, title: "Themes", keywords: "theme palette custom colours fonts corners glass backdrop import export new" },
    SettingEntry { id: "appearance.motion", section: Section::Appearance, title: "Motion", keywords: "animation reduced transitions" },
    SettingEntry { id: "appearance.chart_motion", section: Section::Appearance, title: "Chart Motion", keywords: "snappy smooth cinematic animation" },
    SettingEntry { id: "appearance.frame_rate", section: Section::Appearance, title: "Playback Frame Rate", keywords: "fps 30 60 120 uncapped refresh" },
    SettingEntry { id: "appearance.font_size", section: Section::Appearance, title: FONT_SIZE, keywords: "text typography size larger smaller" },
    SettingEntry { id: "appearance.word_wrap", section: Section::Appearance, title: WORD_WRAP, keywords: "tables text lines wrap" },
    SettingEntry { id: "map.game", section: Section::Map, title: MATCH_GAME, keywords: "revert defaults graphics game follow" },
    SettingEntry { id: "map.anti_aliasing", section: Section::Map, title: "Anti-Aliasing", keywords: "msaa samples smooth edges" },
    SettingEntry { id: "map.texture", section: Section::Map, title: "Texture Quality", keywords: "textures high medium low" },
    SettingEntry { id: "map.vsync", section: Section::Map, title: "Vertical Sync", keywords: "vsync tear frame rate display" },
    SettingEntry { id: "map.frame_limit", section: Section::Map, title: FRAME_LIMIT, keywords: "fps cap battery limit maps" },
    SettingEntry { id: "map.interface_scale", section: Section::Map, title: "Interface Scale", keywords: "zoom ui size dpi" },
    SettingEntry { id: "map.map_scale", section: Section::Map, title: "Map Interface Scale", keywords: "map zoom ui size match game" },
    SettingEntry { id: "map.quality", section: Section::Map, title: "Quality", keywords: "resolution shaders reflections shadows day night cycle" },
    SettingEntry { id: "map.sound", section: Section::Map, title: "Sound", keywords: "volume music ambient voice audio" },
    SettingEntry { id: "map.layers", section: Section::Map, title: MAP_LAYERS, keywords: "world labels tooltips units counters plans parts aircraft missions" },
    SettingEntry { id: "map.visual_mods", section: Section::Map, title: MODS_FOR_ART, keywords: "mods artwork fonts interface visual" },
    SettingEntry { id: "map.fog", section: Section::Map, title: "Fog Of War", keywords: "shroud visibility" },
    SettingEntry { id: "map.muted", section: Section::Map, title: "Mute Map Audio", keywords: "sound volume quiet" },
    SettingEntry { id: "map.diagnostics", section: Section::Map, title: "Technical Overlay", keywords: "fps debug stats overlay diagnostics technical ctrl f3 problems" },
    SettingEntry { id: "about.version", section: Section::About, title: "Version", keywords: "version release channel update stable nightly" },
    SettingEntry { id: "export.encoder", section: Section::About, title: ENCODER, keywords: "export video encoding media foundation ffmpeg mp4" },
    SettingEntry { id: "export.ffmpeg", section: Section::About, title: FFMPEG_PATH, keywords: "export video ffmpeg path executable browse" },
    SettingEntry { id: "about.pages", section: Section::About, title: BUILT_IN_PAGES, keywords: "reset analytics pages layouts defaults restore" },
    SettingEntry { id: "diagnostics.recording", section: Section::About, title: "Recording", keywords: "campaign open branch diagnostics" },
    SettingEntry { id: "diagnostics.report", section: Section::About, title: SUPPORT_REPORT, keywords: "copy log support cache diagnostics" },
];

pub fn matching_settings(query: &str) -> Vec<&'static SettingEntry> {
    let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if terms.is_empty() {
        return Vec::new();
    }
    ENTRIES
        .iter()
        .filter(|entry| {
            let haystack = format!("{} {} {}", entry.title, entry.keywords, section_label(entry.section)).to_lowercase();
            terms.iter().all(|term| haystack.contains(term.as_str()))
        })
        .collect()
}

#[derive(Clone, Copy, Debug)]
struct SearchFlash {
    target: &'static str,
    started_at: f64,
    scrolled: bool,
}

pub fn search_id() -> egui::Id {
    egui::Id::new("settings search field")
}

fn search_query_key() -> egui::Id {
    egui::Id::new("settings search query")
}

fn search_index_key() -> egui::Id {
    egui::Id::new("settings search index")
}

fn search_flash_key() -> egui::Id {
    egui::Id::new("settings search flash")
}

fn opened_key() -> egui::Id {
    egui::Id::new("settings modal opened")
}

fn match_game_key() -> egui::Id {
    egui::Id::new("settings match game asked")
}

fn settings_search_row(ui: &mut egui::Ui, kit: &Kit, query: &mut String, has_results: bool) -> (bool, bool, bool) {
    let c = &kit.c;
    let (rect, row) = ui.allocate_exact_size(egui::vec2(ui.available_width(), c.nav_row_height), egui::Sense::click());
    let id = search_id();
    let focused = ui.memory(|memory| memory.has_focus(id));
    let radius = kit.radius(c.control_radius);
    if row.hovered() || focused {
        ui.painter().rect_filled(rect, radius, kit.ink(c.row_hover_band));
    }
    let lead = egui::Align2::LEFT_CENTER.anchor_size(egui::pos2(rect.left() + c.nav_row_pad_x, rect.center().y), egui::Vec2::splat(c.nav_icon_size));
    crate::icons::paint(ui.painter(), egui::Rect::from_center_size(lead.center(), egui::Vec2::splat(c.nav_glyph_size)), Icon::Search, kit.ink(c.quiet_ink));
    let trailing = egui::Align2::RIGHT_CENTER.anchor_size(egui::pos2(rect.right() - kit.space(SpaceRole::Xs), rect.center().y), egui::Vec2::splat(c.nav_kbd_size));
    let mut cleared = false;
    if query.is_empty() && !focused {
        ui.painter().rect_stroke(trailing, kit.radius(c.chip_radius), egui::Stroke::new(c.control_stroke, kit.ink(c.control_line)), egui::StrokeKind::Inside);
        let key = ui.painter().layout_no_wrap("/".to_owned(), kit.font(c.nav_detail_font), kit.ink(c.quiet_ink));
        ui.painter().galley(egui::Align2::CENTER_CENTER.anchor_size(trailing.center(), key.size()).min, key, kit.ink(c.quiet_ink));
    } else if !query.is_empty() {
        let clear = ui.interact(trailing, id.with("clear"), egui::Sense::click());
        clear.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Clear Settings Search"));
        let ink = if clear.hovered() || clear.has_focus() { kit.ink(c.row_ink) } else { kit.ink(c.quiet_ink) };
        crate::icons::paint(ui.painter(), egui::Rect::from_center_size(trailing.center(), egui::Vec2::splat(c.nav_chevron_size)), Icon::Close, ink);
        if clear.clicked() {
            query.clear();
            cleared = true;
        }
    }
    let x = rect.left() + c.nav_row_pad_x + c.nav_icon_size + c.nav_row_gap;
    let field_rect = egui::Rect::from_min_max(egui::pos2(x, rect.top()), egui::pos2(trailing.left() - kit.space(SpaceRole::Xs), rect.bottom()));
    let field = ui.put(
        field_rect,
        egui::TextEdit::singleline(query)
            .id(id)
            .frame(egui::Frame::NONE)
            .hint_text(kit.text(SEARCH_SETTINGS, c.nav_font, c.quiet_ink))
            .font(kit.font(c.nav_font))
            .text_color(kit.ink(c.row_ink))
            .vertical_align(egui::Align::Center)
            .desired_width(field_rect.width()),
    );
    field.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, SEARCH_SETTINGS_LABEL));
    if row.clicked() {
        field.request_focus();
    }
    if field.has_focus() {
        ui.painter().rect_stroke(rect, radius, egui::Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), egui::StrokeKind::Inside);
        if has_results {
            ui.memory_mut(|memory| memory.set_focus_lock_filter(id, egui::EventFilter { vertical_arrows: true, escape: true, ..Default::default() }));
        }
    }
    let entered = (field.lost_focus() || field.has_focus()) && ui.input(|input| input.key_pressed(egui::Key::Enter));
    let escaped = field.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Escape));
    if escaped {
        query.clear();
        field.surrender_focus();
        cleared = true;
    }
    (entered, cleared, field.has_focus())
}

fn search_result_row(ui: &mut egui::Ui, kit: &Kit, entry: &SettingEntry, selected: bool) -> egui::Response {
    let c = &kit.c;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), c.campaign_row_height), egui::Sense::click());
    let label = format!("{} · {}", entry.title, section_label(entry.section));
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label.as_str());
        info.selected = Some(selected);
        info
    });
    let radius = kit.radius(c.control_radius);
    if response.is_pointer_button_down_on() {
        ui.painter().rect_filled(rect, radius, kit.ink(c.button_press_band));
    } else if selected {
        ui.painter().rect_filled(rect, radius, kit.ink(c.row_selected_band));
    } else if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, radius, kit.ink(c.row_hover_band));
    }
    let lead = egui::Align2::LEFT_CENTER.anchor_size(egui::pos2(rect.left() + c.nav_row_pad_x, rect.center().y), egui::Vec2::splat(c.nav_icon_size));
    crate::icons::paint(ui.painter(), egui::Rect::from_center_size(lead.center(), egui::Vec2::splat(c.nav_glyph_size)), section_icon(entry.section), kit.ink(c.quiet_ink));
    let x = rect.left() + c.nav_row_pad_x + c.nav_icon_size + c.nav_row_gap;
    let width = (rect.right() - c.nav_row_pad_x - x).max(0.0);
    let title = egui::WidgetText::from(kit.text(entry.title, c.nav_font, c.row_ink)).into_galley(ui, Some(egui::TextWrapMode::Truncate), width, egui::TextStyle::Body);
    let subtitle = egui::WidgetText::from(kit.text(section_label(entry.section), c.nav_detail_font, c.quiet_ink)).into_galley(ui, Some(egui::TextWrapMode::Truncate), width, egui::TextStyle::Body);
    let total = title.size().y + subtitle.size().y;
    let top = rect.center().y - f32::midpoint(total, 0.0);
    let title_h = title.size().y;
    ui.painter().galley(egui::pos2(x, top), title, kit.ink(c.row_ink));
    ui.painter().galley(egui::pos2(x, top + title_h), subtitle, kit.ink(c.quiet_ink));
    if response.has_focus() {
        ui.painter().rect_stroke(rect, radius, egui::Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), egui::StrokeKind::Inside);
    }
    response
}

fn nav(ui: &mut egui::Ui, kit: &Kit, section: Section, acts: &mut Vec<Act>) {
    let mut query = ui.ctx().data(|data| data.get_temp::<String>(search_query_key())).unwrap_or_default();
    let preview_results = matching_settings(&query);
    let (entered, cleared, focused) = settings_search_row(ui, kit, &mut query, !preview_results.is_empty());
    let results = matching_settings(&query);
    let mut selected = if cleared { 0 } else { ui.ctx().data(|data| data.get_temp::<usize>(search_index_key())).unwrap_or(0) };
    if results.is_empty() {
        selected = 0;
    } else {
        selected = selected.min(results.len() - 1);
        if focused {
            let (down, up) = ui.input(|input| (input.key_pressed(egui::Key::ArrowDown), input.key_pressed(egui::Key::ArrowUp)));
            if down {
                selected = (selected + 1) % results.len();
            } else if up {
                selected = (selected + results.len() - 1) % results.len();
            }
        }
    }
    ui.add_space(kit.c.sidebar_pad);
    let mut activate: Option<&'static SettingEntry> = None;
    if query.trim().is_empty() {
        for &(at, label) in SECTIONS {
            if crate::chrome::nav_row(ui, kit, section_icon(at), label, at == section).clicked() && at != section {
                acts.push(Act::app(AppEvent::Go(Location::Settings(at))));
            }
        }
    } else {
        if entered && let Some(&entry) = results.get(selected) {
            activate = Some(entry);
        }
        if results.is_empty() {
            egui::Frame::new().inner_margin(Kit::margin(kit.c.nav_row_pad_x, kit.space(SpaceRole::Xs))).show(ui, |ui| {
                ui.label(kit.text(NO_SETTINGS_MATCH, kit.c.nav_detail_font, kit.c.quiet_ink));
            });
        } else {
            egui::ScrollArea::vertical().id_salt("settings search results").auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (index, &entry) in results.iter().enumerate() {
                    if search_result_row(ui, kit, entry, index == selected).clicked() {
                        activate = Some(entry);
                    }
                }
            });
        }
    }
    if let Some(entry) = activate {
        let now = ui.ctx().input(|input| input.time);
        acts.push(Act::app(AppEvent::Go(Location::Settings(entry.section))));
        ui.ctx().data_mut(|data| data.insert_temp(search_flash_key(), SearchFlash { target: entry.id, started_at: now, scrolled: false }));
        query.clear();
        selected = 0;
    }
    ui.ctx().data_mut(|data| {
        if query.is_empty() {
            data.remove::<String>(search_query_key());
            data.remove::<usize>(search_index_key());
        } else {
            data.insert_temp(search_query_key(), query);
            data.insert_temp(search_index_key(), selected);
        }
    });
}

fn change(acts: &mut Vec<Act>, next: Settings) {
    acts.push(Act::app(AppEvent::Settings(next)));
}

#[derive(Clone, Debug, Default)]
pub struct DraftRefused {
    pub dark: Option<String>,
    pub light: Option<String>,
}

pub struct Inputs<'a> {
    pub diagnostics: Option<&'a str>,
    pub map: &'a crate::map_gear::Inputs<'a>,
    pub encoders: Option<&'a str>,
}

pub fn closed(ctx: &egui::Context) {
    ctx.data_mut(|data| data.remove::<f64>(opened_key()));
}

pub fn modal(ctx: &egui::Context, kit: &Kit, app: &App, at: Section, inputs: &Inputs<'_>, drafts: &mut BTreeMap<Folder, String>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let now = ctx.input(|input| input.time);
    let opened = ctx.data_mut(|data| *data.get_temp_mut_or_insert_with(opened_key(), || now));
    let duration = scene_style::Motion { duration_ms: c.settings_modal_open_ms, easing: kit.tokens.motion.hover.easing }.seconds();
    let t = if kit.reduced || duration <= 0.0 { 1.0 } else { (((now - opened) as f32) / duration).clamp(0.0, 1.0) };
    if t < 1.0 {
        ctx.request_repaint();
    }
    let screen = ctx.content_rect();
    let fill = screen.width() < c.settings_modal_fill_below;
    let margin = c.settings_modal_margin;
    let size = if fill { screen.size() } else { egui::vec2((screen.width() - margin - margin).min(c.settings_modal_max_width), (screen.height() - margin - margin).min(c.settings_modal_max_height)) };
    let radius = if fill { egui::CornerRadius::ZERO } else { kit.radius(c.overlay_radius) };
    let backdrop = kit.faded(c.scrim_band, c.scrim_opacity * t);
    let window = kit.tokens.material(scene_style::GlassSurface::Window);
    let shadow = window
        .shadow
        .iter()
        .filter(|layer| layer.colour.alpha > 0.0)
        .max_by(|a, b| a.blur.total_cmp(&b.blur))
        .map(|layer| egui::Shadow {
            offset: [layer.x.round() as i8, layer.y.round() as i8],
            blur: layer.blur.round().clamp(0.0, f32::from(u8::MAX)) as u8,
            spread: layer.spread.round().clamp(0.0, f32::from(u8::MAX)) as u8,
            color: crate::style::paint(layer.colour),
        })
        .unwrap_or_default();
    let plate = kit_ui::overlay_plate(kit, kit_ui::SurfaceLevel::Window).corner_radius(radius).inner_margin(egui::Margin::ZERO).shadow(shadow);
    let response = egui::Modal::new(egui::Id::new("settings modal")).frame(egui::Frame::NONE).backdrop_color(backdrop).show(ctx, |ui| {
        ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
            node.set_role(egui::accesskit::Role::Dialog);
            node.set_label(SETTINGS);
        });
        ui.multiply_opacity(t);
        plate.show(ui, |ui| {
            ui.set_min_size(size);
            ui.set_max_size(size);
            let rect = egui::Rect::from_min_size(ui.max_rect().min, size);
            let nav_rect = egui::Rect::from_min_max(rect.min, egui::pos2(rect.left() + c.settings_nav_width, rect.bottom()));
            let content = egui::Rect::from_min_max(egui::pos2(nav_rect.right(), rect.top()), rect.max);
            ui.painter().vline(nav_rect.right(), rect.y_range(), egui::Stroke::new(c.control_stroke, kit.ink(c.divider_line)));
            ui.scope_builder(egui::UiBuilder::new().max_rect(nav_rect.shrink(c.settings_nav_pad)).id_salt("settings nav"), |ui| {
                ui.spacing_mut().item_spacing.y = kit.space(SpaceRole::Xs);
                nav(ui, kit, at, acts);
            });
            let header = egui::Rect::from_min_max(content.min, egui::pos2(content.right(), content.top() + c.settings_modal_header_height));
            ui.painter().hline(header.x_range(), header.bottom(), egui::Stroke::new(c.control_stroke, kit.ink(c.divider_line)));
            ui.scope_builder(egui::UiBuilder::new().max_rect(header.shrink2(egui::vec2(c.settings_modal_header_pad_x, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)).id_salt("settings header"), |ui| {
                ui.spacing_mut().item_spacing.x = kit.space(SpaceRole::Xs);
                ui.label(kit.text(SETTINGS, TypeRole::Body, c.quiet_ink));
                crate::icons::draw(ui, c.nav_chevron_size, Icon::ChevronRight, kit.ink(c.quiet_ink));
                ui.label(kit.text(section_label(at), TypeRole::BodyStrong, c.overlay_ink));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close = crate::icons::button(ui, kit, Icon::Close, c.popover_action_size, c.popover_small_icon_size, CLOSE_SETTINGS, true);
                    if kit_ui::on_hover_tooltip(close, kit, "Close (Esc)", true).clicked() {
                        acts.push(Act::app(AppEvent::Go(app.back())));
                    }
                });
            });
            let body = egui::Rect::from_min_max(egui::pos2(content.left(), header.bottom()), content.max);
            ui.scope_builder(egui::UiBuilder::new().max_rect(body).id_salt("settings body"), |ui| page(ui, kit, app, at, inputs, drafts, acts));
        });
    });
    let center = response.response.rect.center();
    let scale = c.settings_modal_scale_ratio + (1.0 - c.settings_modal_scale_ratio) * t;
    let about = egui::emath::TSTransform::from_translation(center.to_vec2());
    ctx.set_transform_layer(response.response.layer_id, about * egui::emath::TSTransform::from_scaling(scale) * about.inverse());
    let typing = ctx.memory(|memory| memory.focused()).is_some_and(|id| egui::text_edit::TextEditState::load(ctx, id).is_some());
    let escaped = !typing && !kit_ui::any_popover_open(ctx) && ctx.input(|input| input.key_pressed(egui::Key::Escape));
    if response.backdrop_response.clicked() || escaped {
        acts.push(Act::app(AppEvent::Go(app.back())));
    }
    if !typing && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Slash)) {
        ctx.memory_mut(|memory| memory.request_focus(search_id()));
    }
}

fn section(ui: &mut egui::Ui, kit: &Kit, title: &str, actions: impl FnOnce(&mut egui::Ui), add: impl FnOnce(&mut egui::Ui)) {
    let c = &kit.c;
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), c.settings_section_head_height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.add_space(kit.space(SpaceRole::Xs));
        ui.label(kit.text(title, c.heading_font, c.overlay_ink));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = c.button_gap;
            actions(ui);
        });
    });
    ui.add_space(kit.space(SpaceRole::Sm));
    group(ui, kit, add);
    ui.add_space(c.settings_block_gap);
}

fn group(ui: &mut egui::Ui, kit: &Kit, add: impl FnOnce(&mut egui::Ui)) {
    let c = &kit.c;
    egui::Frame::new().fill(kit.ink(c.menu_control_band)).stroke(egui::Stroke::new(c.control_stroke, kit.ink(c.divider_line))).corner_radius(kit.radius(c.overlay_radius)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        add(ui);
    });
}

fn row_flash(ui: &egui::Ui, kit: &Kit, target_id: &str) -> (Option<egui::Color32>, bool) {
    let c = &kit.c;
    let Some(flash) = ui.ctx().data(|data| data.get_temp::<SearchFlash>(search_flash_key())) else {
        return (None, false);
    };
    if flash.target != target_id {
        return (None, false);
    }
    let duration = f64::from(scene_style::Motion { duration_ms: c.search_flash_ms, easing: kit.tokens.motion.hover.easing }.seconds());
    let now = ui.ctx().input(|input| input.time);
    let elapsed = (now - flash.started_at).max(0.0);
    if duration <= 0.0 || elapsed >= duration {
        ui.ctx().data_mut(|data| data.remove::<SearchFlash>(search_flash_key()));
        return (None, false);
    }
    let strength = if kit.reduced { 1.0 } else { (1.0 - (elapsed / duration) as f32).clamp(0.0, 1.0) };
    ui.ctx().request_repaint();
    (Some(kit.ink(c.placeholder_band).gamma_multiply(strength)), !flash.scrolled)
}

fn settings_row(ui: &mut egui::Ui, kit: &Kit, target_id: &str, first: bool, add: impl FnOnce(&mut egui::Ui)) {
    let c = &kit.c;
    if !first {
        let (line, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), c.control_stroke), egui::Sense::hover());
        ui.painter().rect_filled(line, 0.0, kit.ink(c.divider_line));
    }
    let (flash_fill, needs_scroll) = row_flash(ui, kit, target_id);
    let mut frame = egui::Frame::new().inner_margin(Kit::margin(c.settings_row_pad_x, c.settings_row_pad_y));
    if let Some(fill) = flash_fill {
        frame = frame.fill(fill);
    }
    let response = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height((c.settings_row_min_height - c.settings_row_pad_y - c.settings_row_pad_y).max(0.0));
        add(ui);
    });
    if needs_scroll {
        response.response.scroll_to_me(Some(egui::Align::Center));
        ui.ctx().data_mut(|data| {
            if let Some(mut flash) = data.get_temp::<SearchFlash>(search_flash_key()) {
                flash.scrolled = true;
                data.insert_temp(search_flash_key(), flash);
            }
        });
    }
}

pub(crate) fn row_label(ui: &mut egui::Ui, kit: &Kit, title: &str, hint: Option<&str>) {
    let c = &kit.c;
    egui::Frame::NONE.show(ui, |ui| {
        ui.set_max_width(c.settings_hint_max_width);
        ui.label(kit.text(title, TypeRole::BodyStrong, c.overlay_ink));
        if let Some(hint) = hint {
            ui.add_space(c.popover_compact_pad);
            ui.add(egui::Label::new(kit.text(hint, TypeRole::Label, c.quiet_ink)).wrap());
        }
    });
}

fn row(ui: &mut egui::Ui, kit: &Kit, target_id: &str, first: bool, title: &str, control: impl FnOnce(&mut egui::Ui)) {
    settings_row(ui, kit, target_id, first, |ui| {
        ui.horizontal(|ui| {
            row_label(ui, kit, title, None);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = kit.c.button_gap;
                control(ui);
            });
        });
    });
}

fn status(ui: &mut egui::Ui, kit: &Kit, text: &str) {
    ui.label(kit.text(text, TypeRole::Body, kit.c.quiet_ink));
}

fn page(ui: &mut egui::Ui, kit: &Kit, app: &App, at: Section, inputs: &Inputs<'_>, drafts: &mut BTreeMap<Folder, String>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let settings = app.settings().value();
    let avail = ui.available_width();
    let pad_x = if avail <= c.settings_narrow_below { c.settings_narrow_pad_x } else { c.page_pad_x };
    let inner_w = (avail - pad_x - pad_x).max(c.min_content_width).min(c.settings_max_width);
    let side = f32::midpoint((avail - inner_w).max(0.0), 0.0).max(pad_x);
    egui::ScrollArea::vertical().id_salt(("settings", at)).auto_shrink([false, false]).show(ui, |ui| {
        egui::Frame::new().inner_margin(Kit::insets(side, side, pad_x, c.settings_pad_bottom)).show(ui, |ui| {
            ui.set_width(inner_w);
            ui.spacing_mut().item_spacing.y = 0.0;
            if let Save::Failed { why, .. } = app.settings().state() {
                if kit_ui::notice(ui, kit, Severity::Error, &format!("Couldn’t save your settings: {why}"), Some(crate::chrome::TRY_AGAIN)) {
                    acts.push(Act::app(AppEvent::SettingsWrite(SaveEvent::Retry)));
                }
                ui.add_space(c.settings_row_pad_x);
            }
            match at {
                Section::Folders => folders(ui, kit, app, drafts, acts),
                Section::Appearance => appearance(ui, kit, app, settings, acts),
                Section::Map => map(ui, kit, app, settings, inputs.map, acts),
                Section::About => about(ui, kit, app, settings, inputs, acts),
            }
        });
    });
}

pub fn for_this_session(path: &std::path::Path) -> String {
    format!("This session uses “{}”, given when BattlePlan was started. The folder saved here is used the next time.", path.display())
}

fn folder_row(ui: &mut egui::Ui, kit: &Kit, app: &App, folder: Folder, first: bool, drafts: &mut BTreeMap<Folder, String>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let settings = app.settings().value();
    let session = app.session();
    settings_row(ui, kit, folder.search_id(), first, |ui| {
        let saved = folder.get(settings).map(|path| path.display().to_string()).unwrap_or_default();
        ui.horizontal(|ui| {
            row_label(ui, kit, folder.label(), None);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = c.button_gap;
                if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, CHOOSE).on_hover_text(format!("Choose the {}", folder.label().to_lowercase())).clicked() {
                    acts.push(Act::PickFolder(folder));
                }
                let id = egui::Id::new(("folder", folder));
                let focused = ui.memory(|memory| memory.has_focus(id));
                let draft = drafts.entry(folder).or_insert_with(|| saved.clone());
                if !focused && *draft != saved {
                    draft.clone_from(&saved);
                }
                ui.scope(|ui| {
                    ui.set_width(c.settings_path_width);
                    let response = kit_ui::field(ui, kit, draft, NONE_CHOSEN, id);
                    if response.lost_focus() && draft.trim() != saved {
                        let typed = draft.trim();
                        change(acts, folder.with(settings, (!typed.is_empty()).then(|| PathBuf::from(typed))));
                    }
                });
            });
        });
        let given = match folder {
            Folder::Game => session.game.as_ref(),
            Folder::User => session.user.as_ref(),
            Folder::Recordings => session.recordings.as_ref(),
        };
        if let Some(path) = given {
            ui.add_space(c.popover_compact_pad);
            ui.add(egui::Label::new(kit.text(for_this_session(path), TypeRole::Label, c.quiet_ink)).wrap());
        }
    });
}

fn folders(ui: &mut egui::Ui, kit: &Kit, app: &App, drafts: &mut BTreeMap<Folder, String>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let resolved = app.folders();
    if resolved.game.is_none() || resolved.user.is_none() {
        kit_ui::accent_notice(ui, kit, Icon::Sparkle, WELCOME);
        ui.add_space(c.settings_block_gap);
    }
    section(ui, kit, "Game", |_| {}, |ui| {
        folder_row(ui, kit, app, Folder::Game, true, drafts, acts);
        folder_row(ui, kit, app, Folder::User, false, drafts, acts);
        settings_row(ui, kit, "folders.detect", false, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if kit_ui::button_with_icon(ui, kit, Kind::Secondary, Size::Small, Icon::Search, DETECT_FOLDERS).clicked() {
                    acts.push(Act::DetectFolders);
                }
            });
        });
    });
    section(ui, kit, "Recordings", |_| {}, |ui| folder_row(ui, kit, app, Folder::Recordings, true, drafts, acts));
}

pub fn choice<T: PartialEq + Copy>(ui: &mut egui::Ui, kit: &Kit, current: T, options: &[(T, &str)], mut set: impl FnMut(T)) {
    kit_ui::tabs(ui, kit, |ui| {
        for (value, name) in options.iter().rev() {
            if kit_ui::tab(ui, kit, current == *value, name).clicked() && current != *value {
                set(*value);
            }
        }
    });
}

pub fn select<T: PartialEq + Clone>(ui: &mut egui::Ui, kit: &Kit, id: egui::Id, label: &str, current: &T, options: &[(T, String)]) -> Option<T> {
    let c = &kit.c;
    let shown = options.iter().find(|(value, _)| value == current).map_or("", |(_, name)| name.as_str());
    let trigger = ui
        .scope(|ui| {
            ui.set_min_width(c.settings_select_width);
            kit_ui::button_with_icon(ui, kit, Kind::Secondary, Size::Small, Icon::ChevronDown, shown)
        })
        .inner;
    trigger.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, label);
        info.current_text_value = Some(shown.to_owned());
        info
    });
    if trigger.clicked() {
        kit_ui::popover_toggle(ui.ctx(), id, Some(trigger.id));
    }
    if !kit_ui::popover_is_open(ui.ctx(), id) {
        return None;
    }
    let mut chosen = None;
    let config = kit_ui::PopoverConfig::new(id, kit_ui::AnchorRect::of(trigger.rect), label).align(kit_ui::PopoverAlign::End).min_width(trigger.rect.width()).opener(kit_ui::popover_opener(ui.ctx(), id));
    kit_ui::popover(ui.ctx(), kit, config, |ui, scope, kit| {
        let mut ids = Vec::new();
        egui::ScrollArea::vertical().id_salt(id.with("list")).max_height(kit.c.picker_height).show(ui, |ui| {
            for (value, name) in options {
                let response = kit_ui::menu_row(ui, kit, &MenuItem::new(name).checked(value == current));
                if value == current {
                    scope.autofocus(&response);
                }
                ids.push(response.id);
                if response.clicked() {
                    if value != current {
                        chosen = Some(value.clone());
                    }
                    scope.close();
                }
            }
        });
        kit_ui::menu_keys(ui.ctx(), &ids);
    });
    chosen
}

pub fn slider(ui: &mut egui::Ui, kit: &Kit, label: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>, readout: &str) -> egui::Response {
    let c = &kit.c;
    ui.label(kit.text(readout, TypeRole::Data, c.quiet_ink));
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = c.settings_slider_width;
        let response = ui.add(egui::Slider::new(value, range).integer().show_value(false));
        response.widget_info(|| egui::WidgetInfo::slider(true, f64::from(*value), label));
        response
    })
    .inner
}

fn appearance(ui: &mut egui::Ui, kit: &Kit, app: &App, settings: &Settings, acts: &mut Vec<Act>) {
    let look = &settings.appearance;
    let with = |edit: &dyn Fn(&mut Settings)| {
        let mut next = settings.clone();
        edit(&mut next);
        next
    };
    let mut out = Vec::new();
    section(ui, kit, "Colour Scheme", |_| {}, |ui| {
        settings_row(ui, kit, "appearance.scheme", true, |ui| crate::theme_library::scheme_tiles(ui, kit, settings, &mut out));
    });
    let mut asked = Vec::new();
    section(
        ui,
        kit,
        "Themes",
        |ui| {
            if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, IMPORT_THEME).clicked() {
                asked.push(Act::PickTheme);
            }
            if kit_ui::button_with_icon(ui, kit, Kind::Secondary, Size::Small, Icon::Plus, NEW_THEME).clicked() {
                let mut draft = app_state::look::built_in_theme(app_state::look::reference());
                draft.id = settings.free_theme_id();
                draft.name = settings.free_theme_name(NEW_THEME);
                asked.push(Act::app(AppEvent::Theme(ThemeEvent::Begin { base: None, draft, half: editing_half(kit) })));
            }
        },
        |ui| {
            settings_row(ui, kit, "appearance.themes", true, |ui| crate::theme_library::library(ui, kit, settings, &mut out, acts));
            files_status(ui, kit, app, acts);
        },
    );
    acts.extend(asked);
    section(ui, kit, "Motion", |_| {}, |ui| {
        row(ui, kit, "appearance.motion", true, "Motion", |ui| choice(ui, kit, look.motion, &[(Motion::System, "System"), (Motion::Full, "Full"), (Motion::Reduced, "Reduced")], |motion| out.push(with(&|s| s.appearance.motion = motion))));
        row(ui, kit, "appearance.chart_motion", false, "Chart Motion", |ui| {
            choice(ui, kit, look.chart_motion, &[(ChartMotion::Snappy, "Snappy"), (ChartMotion::Smooth, "Smooth"), (ChartMotion::Cinematic, "Cinematic")], |motion| out.push(with(&|s| s.appearance.chart_motion = motion)));
        });
        row(ui, kit, "appearance.frame_rate", false, "Playback Frame Rate", |ui| {
            choice(ui, kit, look.frame_rate, &[(FrameRate::Thirty, "30"), (FrameRate::Sixty, "60"), (FrameRate::HundredTwenty, "120"), (FrameRate::Uncapped, UNCAPPED)], |rate| out.push(with(&|s| s.appearance.frame_rate = rate)));
        });
    });
    section(ui, kit, "Text", |_| {}, |ui| {
        row(ui, kit, "appearance.font_size", true, FONT_SIZE, |ui| {
            let range = app_state::settings::TEXT_SIZE;
            let sizes: Vec<(u8, String)> = ((range.start().round() as u8)..=(range.end().round() as u8)).map(|size| (size, format!("{size} px"))).collect();
            if let Some(size) = select(ui, kit, egui::Id::new("settings font size"), FONT_SIZE, &settings.typography.size, &sizes) {
                out.push(with(&|s| s.typography.size = size));
            }
        });
        row(ui, kit, "appearance.word_wrap", false, WORD_WRAP, |ui| {
            let mut wrap = settings.typography.word_wrap;
            if kit_ui::switch(ui, kit, &mut wrap, WORD_WRAP).changed() {
                out.push(with(&|s| s.typography.word_wrap = wrap));
            }
        });
    });
    for next in out {
        change(acts, next);
    }
}

pub fn editing_half(kit: &Kit) -> Half {
    app_state::look::half(kit.tokens.mode)
}

fn files_status(ui: &mut egui::Ui, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    use app_state::files::Files;
    match app.files().state() {
        Files::Idle => {}
        Files::Busy { .. } => settings_row(ui, kit, "appearance.file_status", false, |ui| {
            ui.horizontal(|ui| {
                status(ui, kit, WORKING);
                if kit_ui::button(ui, kit, Kind::Quiet, Size::Small, CANCEL_FILE).clicked() {
                    acts.push(Act::app(AppEvent::Files(app_state::files::FilesEvent::Cancel)));
                }
            });
        }),
        Files::Failed { why, .. } => settings_row(ui, kit, "appearance.file_status", false, |ui| {
            if kit_ui::notice(ui, kit, Severity::Error, why, Some(crate::chrome::DISMISS)) {
                acts.push(Act::app(AppEvent::Files(app_state::files::FilesEvent::Dismiss)));
            }
        }),
    }
}

pub fn duplicate(settings: &Settings, theme: &Theme) -> Theme {
    let mut copy = theme.clone();
    copy.id = settings.free_theme_id();
    copy.name = settings.free_theme_name(&format!("{} {COPY_SUFFIX}", theme.name));
    copy
}

pub fn kind_label(kind: ThemeKind) -> &'static str {
    match kind {
        ThemeKind::BuiltIn | ThemeKind::Palette => BUILT_IN_GROUP,
        ThemeKind::Signature => SIGNATURE,
    }
}

fn layers_count(scoped: &crate::map_gear::Scoped, switches: impl Iterator<Item = app_state::map_settings::Switch>) -> (usize, usize) {
    switches.fold((0, 0), |(on, all), switch| {
        let value = scoped.own.switches.get(&switch).copied().or_else(|| crate::map_settings::shown(&scoped.parent.graphics, switch));
        (on + usize::from(value == Some(true)), all + 1)
    })
}

fn chooser(ui: &mut egui::Ui, kit: &Kit, id: egui::Id, label: &str, add: impl FnOnce(&mut egui::Ui, &Kit)) {
    let trigger = kit_ui::button(ui, kit, Kind::Secondary, Size::Small, CHOOSE);
    trigger.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Choose {label}")));
    if trigger.clicked() {
        kit_ui::popover_toggle(ui.ctx(), id, Some(trigger.id));
    }
    if !kit_ui::popover_is_open(ui.ctx(), id) {
        return;
    }
    let config = kit_ui::PopoverConfig::new(id, kit_ui::AnchorRect::of(trigger.rect), label).align(kit_ui::PopoverAlign::End).width(kit.c.widget_settings_width).opener(kit_ui::popover_opener(ui.ctx(), id));
    kit_ui::popover(ui.ctx(), kit, config, |ui, _, kit| {
        egui::ScrollArea::vertical().id_salt(id.with("scroll")).max_height(kit.c.sub_popover_max_height).show(ui, |ui| add(ui, kit));
    });
}

fn map(ui: &mut egui::Ui, kit: &Kit, app: &App, settings: &Settings, inputs: &crate::map_gear::Inputs<'_>, acts: &mut Vec<Act>) {
    use crate::map_gear as gear;
    use app_state::map_settings::{MapChange, MapScope};
    let c = &kit.c;
    let map = &settings.map;
    let scoped = gear::Scoped::of(app, inputs, MapScope::Global);
    let mut out = Vec::new();
    section(ui, kit, gear::GAME_SETTINGS, |_| {}, |ui| {
        settings_row(ui, kit, "map.game", true, |ui| {
            let following = !scoped.own.overrides();
            ui.horizontal(|ui| {
                row_label(ui, kit, MATCH_GAME, None);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut on = following;
                    let response = ui.add_enabled_ui(!following, |ui| kit_ui::switch(ui, kit, &mut on, MATCH_GAME)).inner;
                    if response.changed() && on {
                        ui.data_mut(|data| data.insert_temp(match_game_key(), true));
                    }
                });
            });
            let asked = ui.data(|data| data.get_temp::<bool>(match_game_key()).unwrap_or(false));
            if asked && !following {
                ui.add_space(c.popover_compact_pad);
                gear::reset_scope(ui, kit, &scoped, &gear::changed_groups(&scoped.own), acts);
            }
            if following {
                ui.data_mut(|data| data.remove::<bool>(match_game_key()));
            }
            gear::failure_line(ui, kit, &scoped, acts);
        });
        if let Some(why) = &inputs.game.why {
            settings_row(ui, kit, "map.game_unread", false, |ui| {
                kit_ui::notice(ui, kit, Severity::Warning, &format!("{} {why}", gear::GAME_UNREAD), None);
            });
        }
    });
    section(ui, kit, "Display", |_| {}, |ui| {
        settings_row(ui, kit, "map.anti_aliasing", true, |ui| gear::samples_row(ui, kit, &scoped, dashboard_core::map_settings::sample_counts().as_deref(), acts));
        settings_row(ui, kit, "map.texture", false, |ui| gear::texture_row(ui, kit, &scoped, acts));
        row(ui, kit, "map.vsync", false, "Vertical Sync", |ui| {
            let mut vsync = map.vsync;
            if kit_ui::switch(ui, kit, &mut vsync, "Vertical Sync").changed() {
                let mut next = settings.clone();
                next.map.vsync = vsync;
                out.push(next);
            }
        });
        frame_limit_row(ui, kit, settings, &mut out);
        let scales = [
            Some(("map.interface_scale", "Interface Scale", map.interface_scale, app_state::settings::INTERFACE_SCALE, (|s: &mut Settings, v: u16| s.map.interface_scale = v) as fn(&mut Settings, u16))),
            map.map_scale.map(|scale| ("map.map_scale", "Map Interface Scale", scale, app_state::settings::MAP_SCALE, (|s: &mut Settings, v: u16| s.map.map_scale = Some(v)) as fn(&mut Settings, u16))),
        ];
        for (target_id, label, value, range, set) in scales.into_iter().flatten() {
            row(ui, kit, target_id, false, label, |ui| {
                let mut shown = f32::from(value);
                if slider(ui, kit, label, &mut shown, range, &format!("{value}%")).changed() && shown.round() as u16 != value {
                    let mut next = settings.clone();
                    set(&mut next, shown.round() as u16);
                    out.push(next);
                }
            });
        }
        row(ui, kit, "map.map_scale", false, MATCH_GAME_SCALE, |ui| {
            let mut matched = map.map_scale.is_none();
            if kit_ui::switch(ui, kit, &mut matched, MATCH_GAME_SCALE).changed() {
                let mut next = settings.clone();
                next.map.map_scale = (!matched).then(|| app_state::settings::map_percent(inputs.game.map_scale));
                out.push(next);
            }
        });
    });
    section(ui, kit, "Quality", |_| {}, |ui| {
        for (index, (switch, label)) in gear::QUALITY.iter().enumerate() {
            settings_row(ui, kit, "map.quality", index == 0, |ui| gear::switch_row(ui, kit, &scoped, *switch, label, acts));
        }
    });
    section(ui, kit, gear::SOUND, |_| {}, |ui| {
        for (index, (sound, label)) in gear::SOUNDS.iter().enumerate() {
            settings_row(ui, kit, "map.sound", index == 0, |ui| gear::volume_row(ui, kit, &scoped, *sound, label, acts));
        }
    });
    section(ui, kit, MAP_LAYERS, |_| {}, |ui| {
        for (index, (group, items)) in gear::GROUPS.iter().enumerate() {
            let (on, all) = layers_count(&scoped, items.iter().map(|item| item.switch));
            row(ui, kit, "map.layers", index == 0, group, |ui| {
                chooser(ui, kit, egui::Id::new(("settings map layers", index)), group, |ui, kit| {
                    for item in *items {
                        gear::switch_row(ui, kit, &scoped, item.switch, item.label, acts);
                    }
                    if *group == "Units" {
                        gear::counters_row(ui, kit, app, &scoped, acts);
                    }
                });
                status(ui, kit, &format!("{on} Of {all} On"));
            });
        }
        let (on, all) = layers_count(&scoped, gear::parts().flat_map(|(_, rows)| rows.iter().map(|(switch, _)| *switch)));
        row(ui, kit, "map.layers", false, MAP_PARTS, |ui| {
            chooser(ui, kit, egui::Id::new("settings map parts"), MAP_PARTS, |ui, kit| {
                ui.add(egui::Label::new(kit.text(gear::PARTS_NOTE, TypeRole::Label, kit.c.quiet_ink)).wrap());
                for (title, rows) in gear::parts() {
                    kit_ui::group(ui, kit, title);
                    for (switch, label) in rows {
                        gear::switch_row(ui, kit, &scoped, *switch, label, acts);
                    }
                }
            });
            status(ui, kit, &format!("{on} Of {all} On"));
        });
    });
    section(ui, kit, crate::map_mods::VISUAL_MODS, |_| {}, |ui| {
        row(ui, kit, "map.visual_mods", true, MODS_FOR_ART, |ui| {
            chooser(ui, kit, egui::Id::new("settings visual mods"), MODS_FOR_ART, |ui, kit| crate::map_mods::section(ui, kit, app, inputs, &scoped, acts));
            status(ui, kit, &crate::map_mods::count(crate::map_mods::chosen(&scoped).len()));
        });
    });
    section(ui, kit, "Map View", |_| {}, |ui| {
        row(ui, kit, "map.fog", true, "Fog Of War", |ui| {
            let mut fog = map.fog;
            if kit_ui::switch(ui, kit, &mut fog, "Fog Of War").changed() {
                acts.push(Act::app(AppEvent::MapChoice(MapScope::Global, MapChange::Fog(Some(fog)))));
            }
        });
        for (target_id, label, value, set) in [
            ("map.muted", "Mute Map Audio", map.muted, (|s: &mut Settings, v: bool| s.map.muted = v) as fn(&mut Settings, bool)),
            ("map.diagnostics", "Technical Overlay", map.diagnostics, |s, v| s.map.diagnostics = v),
        ] {
            row(ui, kit, target_id, false, label, |ui| {
                let mut on = value;
                if kit_ui::switch(ui, kit, &mut on, label).changed() {
                    let mut next = settings.clone();
                    set(&mut next, on);
                    out.push(next);
                }
            });
        }
    });
    for next in out {
        change(acts, next);
    }
}

pub fn frame_limit(text: &str) -> Option<Option<u16>> {
    let text = text.trim();
    if text.is_empty() {
        return Some(None);
    }
    let limit: u16 = text.parse().ok()?;
    app_state::settings::FRAME_LIMIT.contains(&f32::from(limit)).then_some(Some(limit))
}

fn frame_limit_row(ui: &mut egui::Ui, kit: &Kit, settings: &Settings, out: &mut Vec<Settings>) {
    let c = &kit.c;
    let saved = settings.map.frame_limit.map(|limit| limit.to_string()).unwrap_or_default();
    let id = egui::Id::new("map frame limit");
    let invalid_id = id.with("invalid");
    settings_row(ui, kit, "map.frame_limit", false, |ui| {
        ui.horizontal(|ui| {
            row_label(ui, kit, FRAME_LIMIT, None);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let focused = ui.memory(|memory| memory.has_focus(id));
                let mut draft = if focused { ui.data(|data| data.get_temp::<String>(id)).unwrap_or_else(|| saved.clone()) } else { saved.clone() };
                ui.scope(|ui| {
                    ui.set_width(c.settings_hex_width);
                    let response = kit_ui::field(ui, kit, &mut draft, NO_LIMIT, id);
                    ui.data_mut(|data| data.insert_temp(id, draft.clone()));
                    if response.lost_focus() {
                        match frame_limit(&draft) {
                            Some(limit) => {
                                ui.data_mut(|data| data.remove::<bool>(invalid_id));
                                if limit != settings.map.frame_limit {
                                    let mut next = settings.clone();
                                    next.map.frame_limit = limit;
                                    out.push(next);
                                }
                            }
                            None => ui.data_mut(|data| {
                                data.insert_temp(invalid_id, true);
                            }),
                        }
                    }
                });
            });
        });
        if ui.data(|data| data.get_temp::<bool>(invalid_id)).unwrap_or(false) {
            ui.label(kit.text(FRAME_LIMIT_HINT, TypeRole::Label, c.quiet_ink));
        }
    });
}

pub fn encoders_note<M, F>(media_foundation: &Result<M, String>, ffmpeg: &Result<F, String>) -> String {
    fn said<T>(name: &str, found: &Result<T, String>) -> String {
        match found {
            Ok(_) => format!("{name}: available."),
            Err(why) => format!("{name}: {why}"),
        }
    }
    format!("{} {}", said("Windows Media Foundation", media_foundation), said("FFmpeg", ffmpeg))
}

fn about(ui: &mut egui::Ui, kit: &Kit, app: &App, settings: &Settings, inputs: &Inputs<'_>, acts: &mut Vec<Act>) {
    use app_state::settings::{Channel, ExportBackend};
    #[derive(Clone, Copy, PartialEq)]
    enum Encoder {
        Auto,
        MediaFoundation,
        Ffmpeg,
    }
    let c = &kit.c;
    let mut out = Vec::new();
    section(ui, kit, "Version And Channel", |_| {}, |ui| {
        row(ui, kit, "about.version", true, "Version", |ui| status(ui, kit, env!("CARGO_PKG_VERSION")));
        row(ui, kit, "about.channel", false, "Channel", |ui| {
            let options = [(Channel::Stable, "Stable".to_owned()), (Channel::Nightly, "Nightly".to_owned())];
            if let Some(channel) = select(ui, kit, egui::Id::new("settings channel"), "Channel", &settings.channel, &options) {
                let mut next = settings.clone();
                next.channel = channel;
                out.push(next);
            }
        });
    });
    let chosen = match &settings.export_backend {
        ExportBackend::Auto => Encoder::Auto,
        ExportBackend::MediaFoundation => Encoder::MediaFoundation,
        ExportBackend::Ffmpeg(_) => Encoder::Ffmpeg,
    };
    let path = match &settings.export_backend {
        ExportBackend::Ffmpeg(path) => path.clone(),
        _ => None,
    };
    section(ui, kit, EXPORT_ENCODING, |_| {}, |ui| {
        row(ui, kit, "export.encoder", true, ENCODER, |ui| {
            let options = [(Encoder::Auto, "Automatic".to_owned()), (Encoder::MediaFoundation, "Windows Media Foundation".to_owned()), (Encoder::Ffmpeg, "FFmpeg".to_owned())];
            if let Some(picked) = select(ui, kit, egui::Id::new("settings encoder"), ENCODER, &chosen, &options) {
                let mut next = settings.clone();
                next.export_backend = match picked {
                    Encoder::Auto => ExportBackend::Auto,
                    Encoder::MediaFoundation => ExportBackend::MediaFoundation,
                    Encoder::Ffmpeg => ExportBackend::Ffmpeg(path.clone()),
                };
                out.push(next);
            }
        });
        if chosen == Encoder::Ffmpeg {
            row(ui, kit, "export.ffmpeg", false, FFMPEG_PATH, |ui| {
                if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, CHOOSE).clicked() {
                    acts.push(Act::PickEncoder);
                }
                let saved = path.as_ref().map(|path| path.display().to_string()).unwrap_or_default();
                let id = egui::Id::new("export ffmpeg path");
                let mut draft = ui.data(|data| data.get_temp::<(String, String)>(id)).filter(|(at, _)| *at == saved).map_or_else(|| saved.clone(), |(_, draft)| draft);
                ui.scope(|ui| {
                    ui.set_width(c.settings_path_width);
                    let response = kit_ui::field(ui, kit, &mut draft, FOUND_ON_PATH, id.with("field"));
                    if response.lost_focus() && draft.trim() != saved {
                        let typed = draft.trim();
                        let mut next = settings.clone();
                        next.export_backend = ExportBackend::Ffmpeg((!typed.is_empty()).then(|| PathBuf::from(typed)));
                        out.push(next);
                    }
                });
                ui.data_mut(|data| data.insert_temp(id, (saved, draft)));
            });
        }
        settings_row(ui, kit, "export.available", false, |ui| {
            ui.add(egui::Label::new(kit.text(inputs.encoders.unwrap_or(ENCODERS_PROBING), TypeRole::Label, c.quiet_ink)).wrap());
        });
    });
    section(ui, kit, "Pages", |_| {}, |ui| reset_pages(ui, kit, app, acts));
    section(ui, kit, DIAGNOSTICS, |_| {}, |ui| {
        match app.campaigns().shown_role().zip(app.campaigns().shown()) {
            Some((role, (recording, branch))) => {
                let mut first = true;
                let row = |ui: &mut egui::Ui, target_id: &str, add: &mut dyn FnMut(&mut egui::Ui)| settings_row(ui, kit, target_id, std::mem::take(&mut first), add);
                crate::recording_diagnostics::rows(ui, kit, (role, recording, branch.id), row, acts);
            }
            None => row(ui, kit, "diagnostics.recording", true, "Recording", |ui| status(ui, kit, NO_CAMPAIGN_OPEN)),
        }
        row(ui, kit, "diagnostics.report", false, SUPPORT_REPORT, |ui| {
            if kit_ui::button_with_icon(ui, kit, Kind::Secondary, Size::Small, Icon::Copy, COPY_REPORT).clicked() {
                acts.push(Act::CopyDiagnostics);
            }
        });
        if let Some(text) = inputs.diagnostics {
            settings_row(ui, kit, "diagnostics.report_text", false, |ui| report(ui, kit, settings.typography.word_wrap, text, egui::Id::new("diagnostics report")));
        }
    });
    for next in out {
        change(acts, next);
    }
}

pub(crate) fn report(ui: &mut egui::Ui, kit: &Kit, wrap: bool, text: &str, id: egui::Id) {
    let mut shown = text;
    if wrap {
        ui.add(egui::TextEdit::multiline(&mut shown).id(id).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY));
        return;
    }
    let font = crate::style::font_of(&kit.tokens, &kit.tokens.diagnostics);
    let ink = kit.ink(kit.c.overlay_ink);
    let room = ui.available_width();
    let mut unwrapped = |ui: &egui::Ui, buffer: &dyn egui::TextBuffer, _: f32| ui.ctx().fonts_mut(|fonts| fonts.layout_no_wrap(buffer.as_str().to_owned(), font.clone(), ink));
    egui::ScrollArea::horizontal().id_salt(id.with("scroll")).show(ui, |ui| {
        ui.add(egui::TextEdit::multiline(&mut shown).id(id).font(egui::TextStyle::Monospace).desired_width(room).layouter(&mut unwrapped));
    });
}

fn reset_pages(ui: &mut egui::Ui, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    let confirming_id = egui::Id::new("settings reset pages confirming");
    let at_defaults = app.pages().at_defaults();
    let confirming = !at_defaults && ui.data(|data| data.get_temp::<bool>(confirming_id).unwrap_or(false));
    let mut next = confirming;
    settings_row(ui, kit, "about.pages", true, |ui| {
        ui.horizontal(|ui| {
            if confirming {
                row_label(ui, kit, RESET_PAGES_TITLE, Some(RESET_PAGES_DETAIL));
            } else {
                row_label(ui, kit, BUILT_IN_PAGES, None);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = kit.c.button_gap;
                if confirming {
                    if kit_ui::button(ui, kit, Kind::Danger, Size::Small, RESET_PAGES).clicked() {
                        acts.push(Act::app(AppEvent::Pages(app_state::pages::PagesEvent::ResetPages)));
                        next = false;
                    }
                    if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, CANCEL).clicked() {
                        next = false;
                    }
                } else if ui.add_enabled_ui(!at_defaults, |ui| kit_ui::button(ui, kit, Kind::Secondary, Size::Small, RESET_PAGES)).inner.clicked() {
                    next = true;
                }
            });
        });
    });
    if next != confirming {
        ui.data_mut(|data| data.insert_temp(confirming_id, next));
    }
}

pub fn prompt(ctx: &egui::Context, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    match app.leaving() {
        app_state::leaving::Leaving::Asking { .. } => {
            let Some(prompt) = app.prompt() else { return };
            kit_ui::modal(ctx, kit, "leave prompt", |ui, kit| {
                kit_ui::heading(ui, kit, prompt.title);
                ui.label(kit.text(&prompt.detail, TypeRole::Body, kit.c.overlay_quiet_ink));
                ui.horizontal_wrapped(|ui| {
                    if prompt.save && kit_ui::button(ui, kit, Kind::Primary, Size::Regular, "Save").clicked() {
                        acts.push(Act::app(AppEvent::Leaving(app_state::leaving::LeavingEvent::Save)));
                    }
                    if kit_ui::button(ui, kit, Kind::Danger, Size::Regular, prompt.discard).clicked() {
                        acts.push(Act::app(AppEvent::Leaving(app_state::leaving::LeavingEvent::Discard)));
                    }
                    if kit_ui::button(ui, kit, Kind::Secondary, Size::Regular, prompt.keep).clicked() {
                        acts.push(Act::app(AppEvent::Leaving(app_state::leaving::LeavingEvent::Stay)));
                    }
                });
            });
        }
        app_state::leaving::Leaving::Finishing { .. } => {
            let Some(prompt) = app.prompt() else { return };
            kit_ui::modal(ctx, kit, "leave finishing", |ui, kit| {
                kit_ui::heading(ui, kit, prompt.title);
                ui.label(kit.text(&prompt.detail, TypeRole::Body, kit.c.overlay_quiet_ink));
                if kit_ui::button(ui, kit, Kind::Secondary, Size::Regular, prompt.keep).clicked() {
                    acts.push(Act::app(AppEvent::Leaving(app_state::leaving::LeavingEvent::Stay)));
                }
            });
        }
        app_state::leaving::Leaving::Staying | app_state::leaving::Leaving::Going { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_sections_are_the_four_pages() {
        let sections: Vec<Section> = SECTIONS.iter().map(|(section, _)| *section).collect();
        assert_eq!(sections, vec![Section::Folders, Section::Appearance, Section::Map, Section::About]);
        assert_eq!(section_label(Section::About), "About & Data");
    }

    #[test]
    fn settings_search_matches_multi_word_queries_across_titles_keywords_and_sections() {
        assert!(matching_settings("").is_empty());
        assert!(matching_settings("   ").is_empty());
        assert!(matching_settings("fog map").iter().any(|entry| entry.id == "map.fog" && entry.section == Section::Map));
        assert!(matching_settings("steam flags").iter().any(|entry| entry.id == "folders.game" && entry.section == Section::Folders));
        assert!(matching_settings("release channel").iter().any(|entry| entry.section == Section::About));
        assert!(matching_settings("theme corners").iter().any(|entry| entry.id == "appearance.themes"));
        assert!(matching_settings("nonexistent-xyz-setting").is_empty());
        assert!(matching_settings("reset pages").iter().any(|entry| entry.id == "about.pages" && entry.section == Section::About));
    }

    #[test]
    fn a_duplicate_takes_a_free_id_and_a_free_name_and_carries_every_colour_and_the_style() {
        let atlas = app_state::look::built_in_theme(app_state::look::built_in("atlas").unwrap());
        let settings = Settings::default();
        let copy = duplicate(&settings, &atlas);
        assert_eq!((copy.id.as_str(), copy.name.as_str()), ("theme-1", "Atlas Copy"));
        let held = settings.with_theme(copy, None);
        let again = duplicate(&held, &atlas);
        assert_eq!((again.id.as_str(), again.name.as_str()), ("theme-2", "Atlas Copy 2"));
        assert_eq!((&again.style, &again.dark), (&atlas.style, &atlas.dark));
    }

    #[test]
    fn about_resets_every_analytics_page_after_asking_and_only_off_the_defaults() {
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let start = || {
            App::new(app_state::app::Start {
                catalogue: crate::catalogue::build(),
                pages: app_state::notice::Restored::Missing,
                settings: app_state::notice::Restored::Read(Settings::default()),
                notes: app_state::notice::Restored::Missing,
                updates_off: None,
                content_ready: true,
                launch: None,
                session: app_state::settings::Folders::default(),
                set_aside: app_state::settings::Folders::default(),
                paths: app_state::settings::PathSyntax::Unix,
                grid: app_state::layout::GridMetrics { row: 16.0, gap: 8.0 },
            })
            .0
        };
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 400.0));
        let frame = |app: &App, events: Vec<egui::Event>| {
            let mut acts = Vec::new();
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| reset_pages(ui, &kit, app, &mut acts));
            out.textures_delta.clear();
            let nodes: Vec<(String, bool, Option<egui::Pos2>)> = out
                .platform_output
                .accesskit_update
                .map(|update| update.nodes.iter().filter_map(|(_, node)| node.label().map(|label| (label.to_owned(), node.is_disabled(), node.bounds().map(|at| egui::pos2(((at.x0 + at.x1) / 2.0) as f32, ((at.y0 + at.y1) / 2.0) as f32))))).collect())
                .unwrap_or_default();
            (nodes, acts)
        };
        let fresh = start();
        frame(&fresh, Vec::new());
        let (nodes, _) = frame(&fresh, Vec::new());
        assert!(nodes.iter().any(|(label, disabled, _)| label == RESET_PAGES && *disabled), "at the defaults Reset Pages is offered but disabled: {nodes:?}");
        let mut changed = start();
        assert!(changed.step(AppEvent::Pages(app_state::pages::PagesEvent::AddPage)).applied());
        let press = |nodes: &[(String, bool, Option<egui::Pos2>)], label: &str| {
            let at = nodes.iter().find(|(name, disabled, _)| name == label && !disabled).and_then(|(.., at)| *at).unwrap_or_else(|| panic!("{label} is offered: {nodes:?}"));
            let click = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            vec![vec![egui::Event::PointerMoved(at), click(true)], vec![click(false)]]
        };
        let (nodes, _) = frame(&changed, Vec::new());
        let mut acts = Vec::new();
        for events in press(&nodes, RESET_PAGES) {
            acts.extend(frame(&changed, events).1);
        }
        assert!(acts.is_empty(), "the first press only asks: {acts:?}");
        let (asking, _) = frame(&changed, Vec::new());
        assert!(asking.iter().any(|(label, ..)| label == CANCEL), "the row asks before it resets: {asking:?}");
        for events in press(&asking, RESET_PAGES) {
            acts.extend(frame(&changed, events).1);
        }
        assert_eq!(acts, [Act::app(AppEvent::Pages(app_state::pages::PagesEvent::ResetPages))], "confirming resets every page");
    }
}

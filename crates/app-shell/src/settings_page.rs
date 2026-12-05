use std::collections::BTreeMap;
use std::path::PathBuf;

use app_state::app::{App, AppEvent, Location, Section};
use app_state::document::{Save, SaveEvent};
use app_state::settings::{BackdropKind, ChartMotion, FontRole, FrameRate, Motion, Scheme, Settings};
use scene_style::{SpaceRole, TypeRole};

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, MenuItem, Severity, Size};
use crate::icons::Icon;

pub const CHOOSE: &str = "Choose…";
pub const IMPORT_THEME: &str = "Import a Theme…";
pub const EXPORT_THEME: &str = "Export";
pub const STORE_IMAGE: &str = "Use an image as the backdrop…";
pub const NEW_THEME: &str = "New Theme";
pub const EDIT_THEME: &str = "Edit";
pub const SAVE_THEME: &str = "Save Theme";
pub const CANCEL_THEME: &str = "Cancel Editing";
pub const THEME_NAME: &str = "Theme name";
pub const BUILT_IN: &str = "BattlePlan";
pub const WORKING: &str = "Working on the file…";
pub const CANCEL_FILE: &str = "Stop";
pub const BACK: &str = "Back to the Campaign";
pub const SEARCH_SETTINGS: &str = "Search settings";
pub const NO_SETTINGS_MATCH: &str = "No matching settings.";
pub const DETECT_FOLDERS: &str = "Detect Folders";
pub const EXPORT_ENCODING: &str = "Export Encoding";
pub const ENCODER: &str = "Video Encoder";
pub const FFMPEG_PATH: &str = "FFmpeg Program";
pub const ENCODERS_PROBING: &str = "Checking which encoders this computer has…";
pub const WELCOME: &str = "Welcome to BattlePlan. Choose your game and Paradox user folders so country flags, portraits and map art can be drawn.";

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

    fn hint(self) -> &'static str {
        match self {
            Folder::Game => "Install folder containing the game executable, flags and map art.",
            Folder::User => "User data folder containing mods and DLC load order.",
            Folder::Recordings => "Folder containing .battleplan campaign recordings.",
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

pub const SECTIONS: &[(Section, &str)] = &[
    (Section::Folders, "Folders"),
    (Section::Appearance, "Appearance"),
    (Section::Graphics, "Map"),
    (Section::Updates, "Updates"),
    (Section::Diagnostics, DIAGNOSTICS),
];

fn section_label(section: Section) -> &'static str {
    SECTIONS.iter().find(|(at, _)| *at == section).map_or("", |(_, label)| *label)
}

fn section_icon(section: Section) -> Icon {
    match section {
        Section::Folders => Icon::Folder,
        Section::Appearance => Icon::Palette,
        Section::Graphics => Icon::Map,
        Section::Updates => Icon::Download,
        Section::Diagnostics => Icon::Info,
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
    SettingEntry { id: "folders.detect", section: Section::Folders, title: "Detect Folders", keywords: "auto locate scan steam" },
    SettingEntry { id: "folders.recordings", section: Section::Folders, title: "Recordings Folder", keywords: "library replays campaigns" },
    SettingEntry { id: "appearance.dark_theme", section: Section::Appearance, title: "Dark Scheme Theme", keywords: "theme palette custom dark" },
    SettingEntry { id: "appearance.light_theme", section: Section::Appearance, title: "Light Scheme Theme", keywords: "theme palette custom light" },
    SettingEntry { id: "appearance.scheme", section: Section::Appearance, title: "Colour Scheme", keywords: "dark light system mode color" },
    SettingEntry { id: "appearance.motion", section: Section::Appearance, title: "Motion", keywords: "animation reduced transitions" },
    SettingEntry { id: "appearance.chart_motion", section: Section::Appearance, title: "Chart Motion", keywords: "snappy smooth cinematic animation" },
    SettingEntry { id: "appearance.frame_rate", section: Section::Appearance, title: "Playback Frame Rate", keywords: "fps 30 60 120 uncapped refresh" },
    SettingEntry { id: "appearance.contrast", section: Section::Appearance, title: "Contrast", keywords: "readability text" },
    SettingEntry { id: "appearance.glass", section: Section::Appearance, title: "Glass", keywords: "blur translucency surface panel" },
    SettingEntry { id: "appearance.chrome_glass", section: Section::Appearance, title: "Chrome Glass", keywords: "sidebar header translucency" },
    SettingEntry { id: "appearance.radius", section: Section::Appearance, title: "Corner Radius", keywords: "rounded corners" },
    SettingEntry { id: "appearance.backdrop", section: Section::Appearance, title: "Backdrop", keywords: "ambient solid image background wallpaper" },
    SettingEntry { id: "appearance.reset", section: Section::Appearance, title: "Reset Appearance", keywords: "defaults restore" },
    SettingEntry { id: "appearance.typography_advanced", section: Section::Appearance, title: "Advanced Typography", keywords: "fonts typography headings diagnostics more" },
    SettingEntry { id: "appearance.interface_font", section: Section::Appearance, title: "Interface Font", keywords: "typography typeface text size menus labels controls" },
    SettingEntry { id: "appearance.display_font", section: Section::Appearance, title: "Headings Font", keywords: "typography typeface titles widget country names size" },
    SettingEntry { id: "appearance.tables_font", section: Section::Appearance, title: "Tables Font", keywords: "typography typeface data tables" },
    SettingEntry { id: "appearance.diagnostics_font", section: Section::Appearance, title: "Diagnostics Font", keywords: "typography monospace technical report size" },
    SettingEntry { id: "appearance.word_wrap", section: Section::Appearance, title: "Word Wrapping", keywords: "tables text lines wrap" },
    SettingEntry { id: "appearance.reset_typography", section: Section::Appearance, title: "Reset Typography", keywords: "fonts sizes defaults restore" },
    SettingEntry { id: "appearance.pages", section: Section::Appearance, title: "Built-in Pages and Layouts", keywords: "reset analytics pages layouts defaults restore" },
    SettingEntry { id: "map.game", section: Section::Graphics, title: "Game Settings", keywords: "revert defaults graphics game follow" },
    SettingEntry { id: "map.anti_aliasing", section: Section::Graphics, title: "Anti-aliasing", keywords: "msaa samples smooth edges" },
    SettingEntry { id: "map.texture", section: Section::Graphics, title: "Texture Quality", keywords: "textures high medium low" },
    SettingEntry { id: "map.vsync", section: Section::Graphics, title: "Vertical Sync", keywords: "vsync tear frame rate display" },
    SettingEntry { id: "map.frame_limit", section: Section::Graphics, title: "Frame Rate Limit", keywords: "fps cap battery limit maps" },
    SettingEntry { id: "map.interface_scale", section: Section::Graphics, title: "Interface Scale %", keywords: "zoom ui size dpi" },
    SettingEntry { id: "map.map_scale", section: Section::Graphics, title: "Map Interface Scale", keywords: "map zoom ui size match game" },
    SettingEntry { id: "map.quality", section: Section::Graphics, title: "Quality", keywords: "resolution shaders reflections shadows day night cycle" },
    SettingEntry { id: "map.world", section: Section::Graphics, title: "World", keywords: "water borders rivers trees railways buildings sky weather explosions" },
    SettingEntry { id: "map.labels", section: Section::Graphics, title: "Labels and Tooltips", keywords: "country city names text tooltips" },
    SettingEntry { id: "map.units", section: Section::Graphics, title: "Units", keywords: "3d units counters icons nato arrows" },
    SettingEntry { id: "map.counters", section: Section::Graphics, title: "Counters Shown For", keywords: "players countries filter" },
    SettingEntry { id: "map.plans", section: Section::Graphics, title: "Plans", keywords: "battle plans allied fronts" },
    SettingEntry { id: "map.advanced", section: Section::Graphics, title: "Advanced", keywords: "parts layers aircraft missions" },
    SettingEntry { id: "map.sound", section: Section::Graphics, title: "Sound", keywords: "volume music ambient voice audio" },
    SettingEntry { id: "map.visual_mods", section: Section::Graphics, title: "Visual Mods", keywords: "mods artwork fonts interface" },
    SettingEntry { id: "map.fog", section: Section::Graphics, title: "Fog of War", keywords: "shroud visibility" },
    SettingEntry { id: "map.diagnostics", section: Section::Graphics, title: "Technical Overlay", keywords: "fps debug stats overlay diagnostics technical ctrl f3 problems" },
    SettingEntry { id: "map.muted", section: Section::Graphics, title: "Mute Map Audio", keywords: "sound volume quiet" },
    SettingEntry { id: "export.encoder", section: Section::Graphics, title: ENCODER, keywords: "export video encoding media foundation ffmpeg mp4" },
    SettingEntry { id: "export.ffmpeg", section: Section::Graphics, title: FFMPEG_PATH, keywords: "export video ffmpeg path executable browse" },
    SettingEntry { id: "updates.channel", section: Section::Updates, title: "Updates", keywords: "version release channel check" },
    SettingEntry { id: "diagnostics.recording", section: Section::Diagnostics, title: "Recording", keywords: "campaign open branch" },
    SettingEntry { id: "diagnostics.report", section: Section::Diagnostics, title: "Diagnostic Report", keywords: "copy log support cache" },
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

fn search_query_key() -> egui::Id {
    egui::Id::new("settings search query")
}

fn search_index_key() -> egui::Id {
    egui::Id::new("settings search index")
}

fn search_flash_key() -> egui::Id {
    egui::Id::new("settings search flash")
}

fn settings_search_row(ui: &mut egui::Ui, kit: &Kit, query: &mut String, has_results: bool) -> (bool, bool, bool) {
    let c = &kit.c;
    let (rect, row) = ui.allocate_exact_size(egui::vec2(ui.available_width(), c.nav_row_height), egui::Sense::click());
    let id = crate::chrome::search_id();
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
    field.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, SEARCH_SETTINGS));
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

pub fn nav(ui: &mut egui::Ui, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    if crate::chrome::nav_row(ui, kit, Icon::ChevronLeft, BACK, false).clicked() {
        acts.push(Act::app(AppEvent::Go(app.back())));
    }
    ui.add_space(kit.c.sidebar_pad);
    let mut query = ui.ctx().data(|data| data.get_temp::<String>(search_query_key())).unwrap_or_default();
    let preview_results = matching_settings(&query);
    let (entered, cleared, focused) = settings_search_row(ui, kit, &mut query, !preview_results.is_empty());
    let results = matching_settings(&query);
    let mut selected = if cleared {
        0
    } else {
        ui.ctx().data(|data| data.get_temp::<usize>(search_index_key())).unwrap_or(0)
    };
    if !results.is_empty() {
        selected = selected.min(results.len() - 1);
        if focused {
            let (down, up) = ui.input(|input| (input.key_pressed(egui::Key::ArrowDown), input.key_pressed(egui::Key::ArrowUp)));
            if down {
                selected = (selected + 1) % results.len();
            } else if up {
                selected = (selected + results.len() - 1) % results.len();
            }
        }
    } else {
        selected = 0;
    }
    ui.add_space(kit.c.sidebar_pad);
    let mut activate: Option<&'static SettingEntry> = None;
    if !query.trim().is_empty() {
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
    } else {
        for &(section, label) in SECTIONS {
            if crate::chrome::nav_row(ui, kit, section_icon(section), label, app.location() == Location::Settings(section)).clicked() {
                acts.push(Act::app(AppEvent::Go(Location::Settings(section))));
            }
        }
    }
    if let Some(entry) = activate {
        let now = ui.ctx().input(|input| input.time);
        acts.push(Act::app(AppEvent::Go(Location::Settings(entry.section))));
        ui.ctx().data_mut(|data| {
            data.insert_temp(search_flash_key(), SearchFlash { target: entry.id, started_at: now, scrolled: false });
        });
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

pub const NOT_BUILT: &str = "This section isn’t built in the native app yet.";

#[derive(Clone, Debug, Default)]
pub struct DraftRefused {
    pub dark: Option<String>,
    pub light: Option<String>,
}

pub const COPY: &str = "Copy";
pub const HELD_AT: &str = "Held at";
pub const DRAFT_REFUSED: &str = "These colours can’t be used yet";
pub const DIAGNOSTICS: &str = "Diagnostics";
#[derive(Clone, Copy, PartialEq, Eq)]
enum Backdrop {
    Ambient,
    Solid,
    Image,
}

pub const BACKDROP_HINT: &str = "Behind the sidebar, the top bar and the pages. An image is kept but drawn as Ambient for now.";
pub const RESET: &str = "Reset";
pub const RESET_APPEARANCE: &str = "Reset Appearance";
pub const RESET_APPEARANCE_HINT: &str = "Colour scheme, themes chosen, motion, frame rate, backdrop, contrast, glass and corners go back to their defaults. Your custom themes are kept.";
pub const UNCAPPED: &str = "Uncapped";
pub const ANALYTICS_PAGES: &str = "Analytics Pages";
pub const BUILT_IN_PAGES: &str = "Built-in Pages and Layouts";
pub const BUILT_IN_PAGES_HINT: &str = "Restores the built-in pages with their names, order and widget layouts, and removes pages you added. Open campaigns stay open.";
pub const PAGES_AT_DEFAULTS: &str = "Your pages and layouts are the defaults.";
pub const RESET_PAGES: &str = "Reset Pages";
pub const RESET_PAGES_TITLE: &str = "Reset all analytics pages?";
pub const RESET_PAGES_DETAIL: &str = "Pages you added and every layout change are removed, and the built-in pages return. This can’t be undone.";
pub const CANCEL: &str = "Cancel";
pub const FRAME_RATE_HINT: &str = "How often charts move during playback. Uncapped follows the display’s refresh rate.";
pub const DIAGNOSTICS_OVERLAY_HINT: &str = "Frame rate, map statistics and the map’s problems over the map. Ctrl+F3 switches it anywhere, even while typing.";

fn section_header(ui: &mut egui::Ui, kit: &Kit, title: &str, description: &str) {
    let c = &kit.c;
    egui::Frame::NONE.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(kit.text(title, c.settings_title_font, c.overlay_ink));
        ui.add_space(c.popover_compact_pad);
        ui.scope(|ui| {
            ui.set_max_width(c.settings_desc_max_width);
            ui.add(egui::Label::new(kit.text(description, TypeRole::Body, c.quiet_ink)).wrap());
        });
        ui.add_space(c.settings_block_gap);
    });
}

fn block_heading(ui: &mut egui::Ui, kit: &Kit, title: &str, description: Option<&str>) {
    let c = &kit.c;
    egui::Frame::NONE.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(kit.text(title, c.heading_font, c.overlay_ink));
        if let Some(desc) = description {
            ui.add_space(c.popover_compact_pad);
            ui.scope(|ui| {
                ui.set_max_width(c.settings_desc_max_width);
                ui.add(egui::Label::new(kit.text(desc, TypeRole::Body, c.quiet_ink)).wrap());
            });
        }
        ui.add_space(c.popover_pad);
    });
}

fn panel_group(ui: &mut egui::Ui, kit: &Kit, add: impl FnOnce(&mut egui::Ui)) {
    kit_ui::panel_plate(kit).show(ui, |ui| {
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

pub fn page(ui: &mut egui::Ui, kit: &Kit, app: &App, section: Section, (diagnostics, draft_refused, inputs, installed, encoders): (Option<&str>, &DraftRefused, &crate::map_gear::Inputs<'_>, Option<&[scene_text::InstalledFamily]>, Option<&str>), drafts: &mut BTreeMap<Folder, String>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let settings = app.settings().value();
    let avail = ui.available_width();
    let narrow = avail <= c.settings_narrow_below;
    let pad_x = if narrow { c.settings_narrow_pad_x } else { c.page_pad_x };
    let pad_top = pad_x;
    let inner_w = (avail - pad_x - pad_x).max(c.min_content_width).min(c.settings_max_width);
    let side = f32::midpoint((avail - inner_w).max(0.0), 0.0).max(pad_x);
    egui::ScrollArea::vertical().id_salt(("settings", section)).auto_shrink([false, false]).show(ui, |ui| {
        egui::Frame::new().inner_margin(Kit::insets(side, side, pad_top, c.settings_pad_bottom)).show(ui, |ui| {
            ui.set_width(inner_w);
            ui.spacing_mut().item_spacing.y = 0.0;
            if let Save::Failed { why, .. } = app.settings().state()
                && section != Section::Graphics
            {
                if kit_ui::notice(ui, kit, Severity::Error, &format!("Couldn’t save your settings: {why}"), Some(crate::chrome::TRY_AGAIN)) {
                    acts.push(Act::app(AppEvent::SettingsWrite(SaveEvent::Retry)));
                }
                ui.add_space(c.settings_row_pad_x);
            }
            match section {
                Section::Folders => folders(ui, kit, app, drafts, acts),
                Section::Appearance => appearance(ui, kit, app, settings, (draft_refused, installed), acts),
                Section::Graphics => {
                    map(ui, kit, app, settings, inputs, acts);
                    encoding(ui, kit, settings, encoders, acts);
                }
                Section::Updates => updates(ui, kit),
                Section::Diagnostics => diagnostics_page(ui, kit, app, diagnostics, acts),
            }
        });
    });
}

pub fn for_this_session(path: &std::path::Path) -> String {
    format!("This session uses “{}”, given when BattlePlan was started. The folder saved here is used the next time.", path.display())
}

#[derive(Clone, Copy)]
struct RowMeta<'a> {
    target_id: &'static str,
    first: bool,
    label: &'a str,
    hint: Option<&'a str>,
}

struct SliderSpec<'a> {
    value: &'a mut f32,
    range: std::ops::RangeInclusive<f32>,
    integer: bool,
    readout: &'a str,
}

fn folder_row(ui: &mut egui::Ui, kit: &Kit, app: &App, folder: Folder, first: bool, drafts: &mut BTreeMap<Folder, String>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let settings = app.settings().value();
    let session = app.session();
    settings_row(ui, kit, folder.search_id(), first, |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = c.popover_gap;
            row_label(ui, kit, folder.label(), Some(folder.hint()));
            let saved = folder.get(settings).map(|path| path.display().to_string()).unwrap_or_default();
            let id = egui::Id::new(("folder", folder));
            let focused = ui.memory(|memory| memory.has_focus(id));
            let draft = drafts.entry(folder).or_insert_with(|| saved.clone());
            if !focused && *draft != saved {
                *draft = saved.clone();
            }
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), c.field_height.max(c.button_small_height)), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = c.button_gap;
                if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, CHOOSE)
                    .on_hover_text(format!("Choose the {}", folder.label().to_lowercase()))
                    .clicked()
                {
                    acts.push(Act::PickFolder(folder));
                }
                let response = kit_ui::field(ui, kit, draft, folder.label(), id);
                if response.lost_focus() && draft.trim() != saved {
                    let typed = draft.trim();
                    change(acts, folder.with(settings, (!typed.is_empty()).then(|| PathBuf::from(typed))));
                }
            });
            let given = match folder {
                Folder::Game => session.game.as_ref(),
                Folder::User => session.user.as_ref(),
                Folder::Recordings => session.recordings.as_ref(),
            };
            if let Some(path) = given {
                ui.add(egui::Label::new(kit.text(for_this_session(path), TypeRole::Label, c.quiet_ink)).wrap());
            }
        });
    });
}

fn detect_row(ui: &mut egui::Ui, kit: &Kit, acts: &mut Vec<Act>) {
    settings_row(ui, kit, "folders.detect", false, |ui| {
        ui.horizontal(|ui| {
            row_label(ui, kit, DETECT_FOLDERS, Some("Search Steam libraries and Documents without changing any game files."));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if kit_ui::button_with_icon(ui, kit, Kind::Secondary, Size::Small, Icon::Search, DETECT_FOLDERS).clicked() {
                    acts.push(Act::DetectFolders);
                }
            });
        });
    });
}

fn folders(ui: &mut egui::Ui, kit: &Kit, app: &App, drafts: &mut BTreeMap<Folder, String>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    section_header(ui, kit, "Folders", "Where BattlePlan finds game art, mods, and your campaign recordings.");
    let resolved = app.folders();
    if resolved.game.is_none() || resolved.user.is_none() {
        kit_ui::accent_notice(ui, kit, Icon::Sparkle, WELCOME);
        ui.add_space(c.settings_row_pad_x);
    }
    block_heading(ui, kit, "Game", Some("Used only for country flags, portraits and map art."));
    panel_group(ui, kit, |ui| {
        folder_row(ui, kit, app, Folder::Game, true, drafts, acts);
        folder_row(ui, kit, app, Folder::User, false, drafts, acts);
        detect_row(ui, kit, acts);
    });
    ui.add_space(c.settings_block_gap);
    block_heading(ui, kit, "Recordings", Some("Campaign recordings listed in your library."));
    panel_group(ui, kit, |ui| {
        folder_row(ui, kit, app, Folder::Recordings, true, drafts, acts);
    });
}

fn choice_row<T: PartialEq + Copy>(ui: &mut egui::Ui, kit: &Kit, meta: RowMeta<'_>, current: T, options: &[(T, &str)], mut set: impl FnMut(T)) {
    let c = &kit.c;
    settings_row(ui, kit, meta.target_id, meta.first, |ui| {
        ui.horizontal(|ui| {
            ui.label(kit.text(meta.label, TypeRole::BodyStrong, c.overlay_ink));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let width_id = egui::Id::new(("choice width", meta.target_id));
                let was = ui.data(|data| data.get_temp::<f32>(width_id)).unwrap_or_default();
                let placed = ui.allocate_ui_with_layout(egui::vec2(was, 0.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    kit_ui::tabs(ui, kit, |ui| {
                        for (value, name) in options {
                            if kit_ui::tab(ui, kit, current == *value, name).clicked() && current != *value {
                                set(*value);
                            }
                        }
                    });
                });
                let now = placed.response.rect.width();
                if (now - was).abs() >= c.control_stroke {
                    ui.data_mut(|data| data.insert_temp(width_id, now));
                    ui.ctx().request_repaint();
                }
            });
        });
        if let Some(hint) = meta.hint {
            ui.add_space(c.popover_compact_pad);
            ui.scope(|ui| {
                ui.set_max_width(c.settings_hint_max_width);
                ui.add(egui::Label::new(kit.text(hint, TypeRole::Label, c.quiet_ink)).wrap());
            });
        }
    });
}

fn slider_row(ui: &mut egui::Ui, kit: &Kit, meta: RowMeta<'_>, held_note: Option<&str>, spec: SliderSpec<'_>) -> bool {
    let c = &kit.c;
    let mut changed = false;
    settings_row(ui, kit, meta.target_id, meta.first, |ui| {
        ui.horizontal(|ui| {
            egui::Frame::NONE.show(ui, |ui| {
                ui.set_max_width(c.settings_hint_max_width);
                ui.label(kit.text(meta.label, TypeRole::BodyStrong, c.overlay_ink));
                if let Some(hint) = meta.hint {
                    ui.add_space(c.popover_compact_pad);
                    ui.add(egui::Label::new(kit.text(hint, TypeRole::Label, c.quiet_ink)).wrap());
                }
                if let Some(note) = held_note {
                    ui.add_space(c.popover_compact_pad);
                    ui.add(egui::Label::new(kit.text(note, TypeRole::Label, c.quiet_ink)).wrap());
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = c.notice_gap;
                egui::Frame::new()
                    .fill(kit.ink(c.button_band))
                    .stroke(egui::Stroke::new(c.control_stroke, kit.ink(c.divider_line)))
                    .corner_radius(kit.radius(c.chip_radius))
                    .inner_margin(Kit::margin(c.row_pad_x, c.popover_compact_pad))
                    .show(ui, |ui| {
                        ui.set_width(c.settings_readout_width);
                        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                            ui.label(kit.text(spec.readout, TypeRole::Data, c.overlay_ink));
                        });
                    });
                ui.scope(|ui| {
                    ui.spacing_mut().slider_width = c.settings_slider_width;
                    let mut slider = egui::Slider::new(spec.value, spec.range).show_value(false);
                    if spec.integer {
                        slider = slider.integer();
                    }
                    let response = ui.add(slider);
                    response.widget_info(|| egui::WidgetInfo::slider(true, f64::from(*spec.value), meta.label));
                    changed = response.changed();
                });
            });
        });
    });
    changed
}

fn switch_row(ui: &mut egui::Ui, kit: &Kit, meta: RowMeta<'_>, on: &mut bool) -> bool {
    let mut changed = false;
    settings_row(ui, kit, meta.target_id, meta.first, |ui| {
        ui.horizontal(|ui| {
            row_label(ui, kit, meta.label, meta.hint);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                changed = kit_ui::switch(ui, kit, on, meta.label).changed();
            });
        });
    });
    changed
}

fn themes(ui: &mut egui::Ui, kit: &Kit, app: &App, settings: &Settings, draft_refused: &DraftRefused, acts: &mut Vec<Act>) {
    use app_state::files::Files;
    use app_state::settings::{ThemeEditor, ThemeEvent};
    let c = &kit.c;
    kit_ui::heading(ui, kit, "Themes");
    egui::Frame::NONE.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add_space(c.popover_compact_pad);
        ui.scope(|ui| {
            ui.set_max_width(c.settings_desc_max_width);
            ui.add(egui::Label::new(kit.text("Choose a built-in or custom palette for dark and light modes.", TypeRole::Body, c.quiet_ink)).wrap());
        });
        ui.add_space(c.popover_pad);
    });
    let mut listed = vec![(app_state::settings::DEFAULT_THEME.to_owned(), BUILT_IN.to_owned())];
    listed.extend(settings.themes.iter().map(|theme| (theme.id.clone(), theme.name.clone())));
    let mut out = Vec::new();
    panel_group(ui, kit, |ui| {
        for (index, (target_id, label, current, dark)) in [
            ("appearance.dark_theme", "Dark Scheme Theme", &settings.appearance.dark_theme, true),
            ("appearance.light_theme", "Light Scheme Theme", &settings.appearance.light_theme, false),
        ]
        .into_iter()
        .enumerate()
        {
            settings_row(ui, kit, target_id, index == 0, |ui| {
                ui.horizontal(|ui| {
                    ui.label(kit.text(label, TypeRole::BodyStrong, c.overlay_ink));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        kit_ui::tabs(ui, kit, |ui| {
                            for (id, name) in &listed {
                                let tab = kit_ui::tab(ui, kit, current == id, name);
                                tab.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, current == id, format!("{label}: {name}")));
                                if tab.clicked() && current != id {
                                    let mut next = settings.clone();
                                    if dark {
                                        next.appearance.dark_theme = id.clone();
                                    } else {
                                        next.appearance.light_theme = id.clone();
                                    }
                                    out.push(next);
                                }
                            }
                        });
                    });
                });
            });
        }
        for theme in &settings.themes {
            settings_row(ui, kit, "appearance.custom_theme", false, |ui| {
                ui.horizontal(|ui| {
                    egui::Frame::NONE.show(ui, |ui| {
                        ui.label(kit.text(&theme.name, TypeRole::Body, c.quiet_ink));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = c.button_gap;
                        let export = kit_ui::button(ui, kit, Kind::Quiet, Size::Small, EXPORT_THEME);
                        export.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{EXPORT_THEME} “{}”", theme.name)));
                        if export.clicked() {
                            acts.push(Act::PickExport(theme.clone()));
                        }
                        let edit = kit_ui::button(ui, kit, Kind::Quiet, Size::Small, EDIT_THEME);
                        edit.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{EDIT_THEME} “{}”", theme.name)));
                        if edit.clicked() {
                            acts.push(Act::app(AppEvent::Theme(ThemeEvent::Begin { base: Some(theme.clone()), draft: theme.clone() })));
                        }
                    });
                });
            });
        }
        settings_row(ui, kit, "appearance.theme_actions", false, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = c.button_gap;
                if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, NEW_THEME).clicked() {
                    let taken = |id: &str| settings.themes.iter().any(|theme| theme.id == id);
                    let id = (1..).map(|at: u32| format!("theme-{at}")).find(|id| !taken(id)).unwrap_or_default();
                    let draft = app_state::settings::Theme { id, name: NEW_THEME.into(), dark: crate::theme_file::starting(scene_style::Mode::Dark), light: crate::theme_file::starting(scene_style::Mode::Light) };
                    acts.push(Act::app(AppEvent::Theme(ThemeEvent::Begin { base: None, draft })));
                }
                if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, IMPORT_THEME).clicked() {
                    acts.push(Act::PickTheme);
                }
                if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, STORE_IMAGE).clicked() {
                    acts.push(Act::PickImage);
                }
            });
        });
        match app.files().state() {
            Files::Idle => {}
            Files::Busy { .. } => {
                settings_row(ui, kit, "appearance.file_status", false, |ui| {
                    ui.horizontal(|ui| {
                        egui::Frame::NONE.show(ui, |ui| {
                            ui.label(kit.text(WORKING, TypeRole::Body, c.quiet_ink));
                        });
                        if kit_ui::button(ui, kit, Kind::Quiet, Size::Small, CANCEL_FILE).clicked() {
                            acts.push(Act::app(AppEvent::Files(app_state::files::FilesEvent::Cancel)));
                        }
                    });
                });
            }
            Files::Failed { why, .. } => {
                settings_row(ui, kit, "appearance.file_status", false, |ui| {
                    if kit_ui::notice(ui, kit, Severity::Error, why, Some(crate::chrome::DISMISS)) {
                        acts.push(Act::app(AppEvent::Files(app_state::files::FilesEvent::Dismiss)));
                    }
                });
            }
        }
    });
    for next in out {
        change(acts, next);
    }
    if let ThemeEditor::Editing { draft, .. } = app.theme() {
        ui.add_space(c.settings_row_pad_x);
        theme_editor(ui, kit, draft, draft_refused, acts);
    }
}

fn theme_editor(ui: &mut egui::Ui, kit: &Kit, draft: &app_state::settings::Theme, draft_refused: &DraftRefused, acts: &mut Vec<Act>) {
    use app_state::settings::ThemeEvent;
    let c = &kit.c;
    kit.overlay().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = c.popover_gap;
        kit_ui::heading(ui, kit, &draft.name);
        let field = |ui: &mut egui::Ui, key: &str, label: &str, value: &str| -> Option<String> {
            let id = egui::Id::new(("theme", key));
            let mut text = crate::arrange::drafted(ui, id, value.to_owned());
            let response = kit_ui::field(ui, kit, &mut text, label, id);
            crate::arrange::keep(ui, id, &text);
            (response.lost_focus() && text != value).then_some(text)
        };
        kit_ui::group(ui, kit, THEME_NAME);
        if let Some(name) = field(ui, "name", THEME_NAME, &draft.name) {
            acts.push(Act::app(AppEvent::Theme(ThemeEvent::Edit(app_state::settings::Theme { name, ..draft.clone() }))));
        }
        for (mode, values, refused) in [("dark", &draft.dark, &draft_refused.dark), ("light", &draft.light, &draft_refused.light)] {
            if let Some(why) = refused {
                ui.label(kit.text(format!("{DRAFT_REFUSED} ({mode}): {why}"), TypeRole::Body, c.error_ink));
            }
            for key in crate::theme_file::KEYS {
                let label = format!("{key} ({mode})");
                kit_ui::group(ui, kit, &label);
                let value = values.get(key).cloned().unwrap_or_default();
                let mut edited = None;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = c.button_gap;
                    let (swatch, _) = ui.allocate_exact_size(egui::Vec2::splat(c.settings_swatch_size), egui::Sense::hover());
                    let fill = scene_style::Srgb8::from_hex(&value)
                        .map_or_else(|_| kit.ink(c.button_band), |rgb| egui::Color32::from_rgb(rgb.r, rgb.g, rgb.b));
                    ui.painter().rect(swatch, kit.radius(c.chip_radius), fill, egui::Stroke::new(c.control_stroke, kit.ink(c.control_line)), egui::StrokeKind::Inside);
                    edited = field(ui, &format!("{mode}.{key}"), &label, &value);
                });
                if let Some(text) = edited {
                    let mut next = draft.clone();
                    let map = if mode == "dark" { &mut next.dark } else { &mut next.light };
                    map.insert(key.to_owned(), text);
                    acts.push(Act::app(AppEvent::Theme(ThemeEvent::Edit(next))));
                }
            }
        }
        ui.add_space(c.popover_gap);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = c.button_gap;
            if kit_ui::button(ui, kit, Kind::Primary, Size::Regular, SAVE_THEME).clicked() {
                acts.push(Act::app(AppEvent::Theme(ThemeEvent::Save)));
            }
            if kit_ui::button(ui, kit, Kind::Secondary, Size::Regular, CANCEL_THEME).clicked() {
                acts.push(Act::app(AppEvent::Theme(ThemeEvent::Cancel)));
            }
        });
    });
}

fn appearance(ui: &mut egui::Ui, kit: &Kit, app: &App, settings: &Settings, (draft_refused, installed): (&DraftRefused, Option<&[scene_text::InstalledFamily]>), acts: &mut Vec<Act>) {
    let c = &kit.c;
    section_header(ui, kit, "Appearance", "Themes, colour scheme, motion and glass surfaces.");
    themes(ui, kit, app, settings, draft_refused, acts);
    ui.add_space(c.settings_block_gap);
    let look = &settings.appearance;
    let with = |edit: &dyn Fn(&mut Settings)| {
        let mut next = settings.clone();
        edit(&mut next);
        next
    };
    let mut out = Vec::new();
    let mut pick_image = false;
    block_heading(ui, kit, "Colour and Motion", None);
    panel_group(ui, kit, |ui| {
        choice_row(
            ui,
            kit,
            RowMeta { target_id: "appearance.scheme", first: true, label: "Colour Scheme", hint: Some("Follow the operating system or lock BattlePlan to light or dark mode.") },
            look.scheme,
            &[(Scheme::System, "System"), (Scheme::Light, "Light"), (Scheme::Dark, "Dark")],
            |scheme| out.push(with(&|s| s.appearance.scheme = scheme)),
        );
        choice_row(
            ui,
            kit,
            RowMeta { target_id: "appearance.motion", first: false, label: "Motion", hint: Some("Control interface transitions and animated movement.") },
            look.motion,
            &[(Motion::System, "System"), (Motion::Full, "Full"), (Motion::Reduced, "Reduced")],
            |motion| out.push(with(&|s| s.appearance.motion = motion)),
        );
        choice_row(
            ui,
            kit,
            RowMeta { target_id: "appearance.chart_motion", first: false, label: "Chart Motion", hint: Some("How quickly charts ease between values while scrubbing or playing.") },
            look.chart_motion,
            &[(ChartMotion::Snappy, "Snappy"), (ChartMotion::Smooth, "Smooth"), (ChartMotion::Cinematic, "Cinematic")],
            |motion| out.push(with(&|s| s.appearance.chart_motion = motion)),
        );
        choice_row(
            ui,
            kit,
            RowMeta { target_id: "appearance.frame_rate", first: false, label: "Playback Frame Rate", hint: Some(FRAME_RATE_HINT) },
            look.frame_rate,
            &[(FrameRate::Thirty, "30"), (FrameRate::Sixty, "60"), (FrameRate::HundredTwenty, "120"), (FrameRate::Uncapped, UNCAPPED)],
            |rate| out.push(with(&|s| s.appearance.frame_rate = rate)),
        );
        let backdrop = match look.backdrop.kind {
            BackdropKind::Ambient => Backdrop::Ambient,
            BackdropKind::Solid => Backdrop::Solid,
            BackdropKind::Image(_) => Backdrop::Image,
        };
        choice_row(
            ui,
            kit,
            RowMeta { target_id: "appearance.backdrop", first: false, label: "Backdrop", hint: Some(BACKDROP_HINT) },
            backdrop,
            &[(Backdrop::Ambient, "Ambient"), (Backdrop::Solid, "Solid"), (Backdrop::Image, "Image")],
            |choice| match choice {
                Backdrop::Ambient => out.push(with(&|s| s.appearance.backdrop.kind = BackdropKind::Ambient)),
                Backdrop::Solid => out.push(with(&|s| s.appearance.backdrop.kind = BackdropKind::Solid)),
                Backdrop::Image => pick_image = true,
            },
        );
    });
    ui.add_space(c.settings_block_gap);
    block_heading(ui, kit, "Surface and Glass", None);
    let used = &kit.tokens.appearance;
    panel_group(ui, kit, |ui| {
        for (index, (target_id, label, hint, value, range, set, held)) in [
            ("appearance.contrast", "Contrast", Some("Overall contrast of text and hairlines."), look.contrast, app_state::settings::CONTRAST, (|s: &mut Settings, v: f32| s.appearance.contrast = v) as fn(&mut Settings, f32), None),
            ("appearance.glass", "Glass", Some("Translucency of cards and panels."), look.glass, app_state::settings::GLASS, |s, v| s.appearance.glass = v, Some(used.glass)),
            ("appearance.chrome_glass", "Chrome Glass", Some("Translucency of the sidebar and header."), look.chrome_glass, app_state::settings::CHROME_GLASS, |s, v| s.appearance.chrome_glass = v, Some(used.chrome_glass)),
            ("appearance.radius", "Corner Radius", Some("Roundness of panels and controls."), look.radius, app_state::settings::RADIUS, |s, v| s.appearance.radius = v, None),
        ]
        .into_iter()
        .enumerate()
        {
            let mut shown = value;
            let held_note = held
                .filter(|used| format!("{used:.0}") != format!("{value:.0}"))
                .map(|used| format!("{HELD_AT} {used:.0} so text stays readable on this theme (set to {value:.0})"));
            let readout = format!("{shown:.0}%");
            let meta = RowMeta { target_id, first: index == 0, label, hint };
            let spec = SliderSpec { value: &mut shown, range, integer: false, readout: &readout };
            if slider_row(ui, kit, meta, held_note.as_deref(), spec) && shown != value {
                out.push(with(&|s| set(s, shown)));
            }
        }
    });
    ui.add_space(c.settings_block_gap);
    typography(ui, kit, settings, installed, acts);
    ui.add_space(c.settings_block_gap);
    panel_group(ui, kit, |ui| {
        settings_row(ui, kit, "appearance.reset", true, |ui| {
            ui.horizontal(|ui| {
                row_label(ui, kit, RESET_APPEARANCE, Some(RESET_APPEARANCE_HINT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let at_default = settings.appearance == Settings::default().appearance;
                    if ui.add_enabled_ui(!at_default, |ui| kit_ui::button(ui, kit, Kind::Secondary, Size::Small, RESET)).inner.clicked() {
                        out.push(with(&|s| s.appearance = Settings::default().appearance));
                    }
                });
            });
        });
    });
    ui.add_space(c.settings_block_gap);
    reset_pages(ui, kit, app, acts);
    if pick_image {
        acts.push(Act::PickImage);
    }
    for next in out {
        change(acts, next);
    }
}

pub const TYPOGRAPHY: &str = "Typography";
pub const ADVANCED: &str = "Advanced";
pub const ADVANCED_HINT: &str = "Show the headings and diagnostics fonts.";
pub const SEARCH_FONTS: &str = "Search fonts";
pub const NO_FONTS: &str = "No fonts found.";
pub const BUNDLED_FONT: &str = "Inter";
pub const WORD_WRAP: &str = "Word Wrapping";
pub const WORD_WRAP_HINT: &str = "Wrap long text in tables and technical reports.";
pub const RESET_TYPOGRAPHY: &str = "Reset Typography";
pub const RESET_TYPOGRAPHY_HINT: &str = "Returns every font, text size and wrapping choice here to its default.";
pub const SAMPLE_HEADING: &str = "Campaign overview";
pub const SAMPLE_SUBHEADING: &str = "Research and production";
pub const SAMPLE_INTERFACE: &str = "Example campaign · 12 Mar · 14:00";
pub const SAMPLE_CONTROL: &str = "Preview control";
pub const SAMPLE_TABLE: &[(&str, &str)] = &[("Category", "Value"), ("Equipment production across all active lines", "12,345.67"), ("Coverage", "98.5%")];
pub const SAMPLE_DIAGNOSTICS: &str = "Playback ready\nSamples: 12345    Coverage: complete\nFrame: 16.7 ms   Cache: 128 MiB";

#[derive(Clone, Copy)]
pub struct FontRow {
    pub role: FontRole,
    pub target_id: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
}

pub const FONT_ROWS: &[FontRow] = &[
    FontRow { role: FontRole::Interface, target_id: "appearance.interface_font", label: "Interface Font", hint: "Menus, labels and controls." },
    FontRow { role: FontRole::Display, target_id: "appearance.display_font", label: "Headings Font", hint: "Page headings, country names and widget titles." },
    FontRow { role: FontRole::Tables, target_id: "appearance.tables_font", label: "Tables Font", hint: "Data tables. Unless you choose one, tables use the interface font, as charts do." },
    FontRow { role: FontRole::Diagnostics, target_id: "appearance.diagnostics_font", label: "Diagnostics Font", hint: "Technical reports and recording diagnostics." },
];

pub fn reset_role_label(row: &FontRow) -> String {
    let lower = row.label.to_lowercase();
    if row.role.sizes().is_some() { format!("Reset {lower} and its size") } else { format!("Reset {lower}") }
}

pub fn size_label(row: &FontRow) -> String {
    format!("{} size", row.label)
}

pub fn font_choices<'a>(role: FontRole, installed: &'a [scene_text::InstalledFamily], query: &str) -> Vec<&'a str> {
    let query = query.trim().to_lowercase();
    let wanted = |name: &str| query.is_empty() || name.to_lowercase().contains(&query);
    std::iter::once(BUNDLED_FONT)
        .filter(|name| wanted(name))
        .chain(installed.iter().filter(|family| (!role.monospace() || family.monospace) && family.name != BUNDLED_FONT && wanted(&family.name)).map(|family| family.name.as_str()))
        .collect()
}

pub fn shown_family(settings: &Settings, role: FontRole) -> &str {
    let own = settings.fonts.get(role);
    let inherited = match role {
        FontRole::Display | FontRole::Tables => settings.fonts.get(FontRole::Interface),
        FontRole::Interface | FontRole::Diagnostics => "",
    };
    [own, inherited].into_iter().find(|name| !name.is_empty()).unwrap_or(BUNDLED_FONT)
}

fn font_menu_id(role: FontRole) -> egui::Id {
    egui::Id::new(("font menu", role))
}

fn font_menu(ui: &mut egui::Ui, kit: &Kit, row: &FontRow, (settings, installed): (&Settings, Option<&[scene_text::InstalledFamily]>), out: &mut Vec<Settings>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let id = font_menu_id(row.role);
    let shown = shown_family(settings, row.role);
    let trigger = kit_ui::button(ui, kit, Kind::Secondary, Size::Small, shown);
    trigger.widget_info(|| choice_info(row.label, shown));
    if trigger.clicked() {
        kit_ui::popover_toggle(ui.ctx(), id, Some(trigger.id));
        acts.push(Act::ListFonts);
    }
    if !kit_ui::popover_is_open(ui.ctx(), id) {
        return;
    }
    let query_id = id.with("query");
    let config = kit_ui::PopoverConfig::new(id, kit_ui::AnchorRect::of(trigger.rect), row.label).align(kit_ui::PopoverAlign::End).width(c.menu_width).opener(kit_ui::popover_opener(ui.ctx(), id));
    kit_ui::popover(ui.ctx(), kit, config, |ui, scope, kit| {
        let mut query = ui.data(|data| data.get_temp::<String>(query_id)).unwrap_or_default();
        let search = kit_ui::field(ui, kit, &mut query, SEARCH_FONTS, query_id.with("field"));
        scope.autofocus(&search);
        ui.data_mut(|data| data.insert_temp(query_id, query.clone()));
        let Some(installed) = installed else {
            let (area, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), c.menu_row_min_height), egui::Sense::hover());
            kit.busy(ui, area);
            ui.ctx().request_repaint();
            return;
        };
        let choices = font_choices(row.role, installed, &query);
        if choices.is_empty() {
            ui.label(kit.text(NO_FONTS, TypeRole::Body, c.quiet_ink));
            return;
        }
        let current = settings.fonts.get(row.role);
        let picked = if search.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) { choices.first().copied() } else { None };
        let mut chosen = picked;
        let mut ids = Vec::new();
        egui::ScrollArea::vertical().id_salt(id.with("list")).max_height(c.picker_height).show_rows(ui, c.menu_row_min_height, choices.len(), |ui, rows| {
            for &name in &choices[rows] {
                let is_current = if name == BUNDLED_FONT { current.is_empty() } else { current == name };
                let response = kit_ui::menu_row(ui, kit, &MenuItem::new(name).checked(is_current));
                ids.push(response.id);
                if response.clicked() {
                    chosen = Some(name);
                }
            }
        });
        kit_ui::menu_keys(ui.ctx(), &ids);
        if let Some(name) = chosen {
            let family = if name == BUNDLED_FONT { "" } else { name };
            if family != current {
                out.push(settings.with_font(row.role, family));
            }
            ui.data_mut(|data| data.remove::<String>(query_id));
            scope.close();
        }
    });
}

fn size_menu(ui: &mut egui::Ui, kit: &Kit, row: &FontRow, settings: &Settings, out: &mut Vec<Settings>) {
    let (Some(range), Some(size)) = (row.role.sizes(), settings.typography.size(row.role)) else { return };
    let label = size_label(row);
    let id = egui::Id::new(("font size", row.role));
    let shown = format!("{size}px");
    let trigger = kit_ui::button(ui, kit, Kind::Secondary, Size::Small, &shown);
    trigger.widget_info(|| choice_info(&label, &shown));
    if trigger.clicked() {
        kit_ui::popover_toggle(ui.ctx(), id, Some(trigger.id));
    }
    if !kit_ui::popover_is_open(ui.ctx(), id) {
        return;
    }
    let config = kit_ui::PopoverConfig::new(id, kit_ui::AnchorRect::of(trigger.rect), &label).align(kit_ui::PopoverAlign::End).opener(kit_ui::popover_opener(ui.ctx(), id));
    kit_ui::popover(ui.ctx(), kit, config, |ui, scope, kit| {
        let sizes: Vec<u8> = ((*range.start() as u8)..=(*range.end() as u8)).collect();
        let mut ids = Vec::new();
        egui::ScrollArea::vertical().id_salt(id.with("list")).max_height(kit.c.picker_height).show(ui, |ui| {
            for option in sizes {
                let text = format!("{option}px");
                let response = kit_ui::menu_row(ui, kit, &MenuItem::new(&text).checked(option == size));
                scope.autofocus(&response);
                ids.push(response.id);
                if response.clicked() {
                    if option != size {
                        out.push(settings.with_size(row.role, option));
                    }
                    scope.close();
                }
            }
        });
        kit_ui::menu_keys(ui.ctx(), &ids);
    });
}

fn choice_info(label: &str, value: &str) -> egui::WidgetInfo {
    let mut info = egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, label);
    info.current_text_value = Some(value.to_owned());
    info
}

fn font_sample(ui: &mut egui::Ui, kit: &Kit, row: &FontRow, settings: &Settings) {
    use scene_style::TypeFamily;
    let c = &kit.c;
    let tokens = &kit.tokens;
    let in_role = |role: TypeRole, family: TypeFamily| tokens.type_scale.get(role).in_family(family);
    ui.add_space(c.popover_compact_pad);
    match row.role {
        FontRole::Interface => {
            if !settings.typography.advanced {
                ui.label(crate::style::styled_text(tokens, SAMPLE_HEADING, &tokens.type_scale.title, kit.ink(c.overlay_ink)));
                ui.label(kit.text(SAMPLE_SUBHEADING, TypeRole::Body, c.quiet_ink));
            }
            ui.horizontal(|ui| {
                ui.label(kit.text(SAMPLE_INTERFACE, TypeRole::Body, c.overlay_ink));
                egui::Frame::new().fill(kit.ink(c.button_band)).corner_radius(kit.radius(c.chip_radius)).inner_margin(Kit::margin(c.button_pad_x, c.popover_compact_pad)).show(ui, |ui| {
                    ui.label(kit.text(SAMPLE_CONTROL, c.button_font, c.button_ink));
                });
            });
        }
        FontRole::Display => {
            ui.label(crate::style::styled_text(tokens, SAMPLE_HEADING, &tokens.type_scale.title, kit.ink(c.overlay_ink)));
            ui.label(kit.text(SAMPLE_SUBHEADING, TypeRole::Body, c.quiet_ink));
        }
        FontRole::Tables => {
            let wrap = settings.typography.word_wrap;
            for (index, &(name, value)) in SAMPLE_TABLE.iter().enumerate() {
                let head = index == 0;
                let (name_role, value_role, ink) = if head { (TypeRole::LabelStrong, TypeRole::LabelStrong, c.quiet_ink) } else { (TypeRole::Body, TypeRole::Data, c.overlay_ink) };
                ui.horizontal(|ui| {
                    ui.scope(|ui| {
                        ui.set_max_width(c.settings_hint_max_width);
                        let label = egui::Label::new(crate::style::styled_text(tokens, name, &in_role(name_role, TypeFamily::Tables), kit.ink(ink)));
                        ui.add(if wrap { label.wrap() } else { label.truncate() });
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(crate::style::styled_text(tokens, value, &in_role(value_role, TypeFamily::Tables), kit.ink(ink)));
                    });
                });
            }
        }
        FontRole::Diagnostics => report(ui, kit, settings.typography.word_wrap, SAMPLE_DIAGNOSTICS, egui::Id::new("diagnostics sample")),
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

fn font_row(ui: &mut egui::Ui, kit: &Kit, row: &FontRow, (settings, installed): (&Settings, Option<&[scene_text::InstalledFamily]>), out: &mut Vec<Settings>, acts: &mut Vec<Act>) {
    settings_row(ui, kit, row.target_id, false, |ui| {
        ui.horizontal(|ui| {
            row_label(ui, kit, row.label, Some(row.hint));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = kit.c.button_gap;
                size_menu(ui, kit, row, settings, out);
                font_menu(ui, kit, row, (settings, installed), out, acts);
                if settings.role_changed(row.role) {
                    let label = reset_role_label(row);
                    let reset = kit_ui::button_with_icon(ui, kit, Kind::Secondary, Size::Small, Icon::Refresh, RESET);
                    reset.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label.clone()));
                    if reset.clicked() {
                        out.push(settings.with_role_reset(row.role));
                    }
                }
            });
        });
        font_sample(ui, kit, row, settings);
    });
}

fn typography(ui: &mut egui::Ui, kit: &Kit, settings: &Settings, installed: Option<&[scene_text::InstalledFamily]>, acts: &mut Vec<Act>) {
    let mut out = Vec::new();
    let searched_advanced = flash_target(ui).is_some_and(|target| FONT_ROWS.iter().any(|row| row.role.advanced() && row.target_id == target));
    if searched_advanced && !settings.typography.advanced {
        let mut next = settings.clone();
        next.typography.advanced = true;
        change(acts, next);
    }
    block_heading(ui, kit, TYPOGRAPHY, None);
    panel_group(ui, kit, |ui| {
        let mut advanced = settings.typography.advanced;
        if switch_row(ui, kit, RowMeta { target_id: "appearance.typography_advanced", first: true, label: ADVANCED, hint: Some(ADVANCED_HINT) }, &mut advanced) {
            let mut next = settings.clone();
            next.typography.advanced = advanced;
            out.push(next);
        }
        for row in FONT_ROWS.iter().filter(|row| advanced || !row.role.advanced()) {
            font_row(ui, kit, row, (settings, installed), &mut out, acts);
        }
        let mut wrap = settings.typography.word_wrap;
        if switch_row(ui, kit, RowMeta { target_id: "appearance.word_wrap", first: false, label: WORD_WRAP, hint: Some(WORD_WRAP_HINT) }, &mut wrap) {
            let mut next = settings.clone();
            next.typography.word_wrap = wrap;
            out.push(next);
        }
        if settings.typography_changed() {
            settings_row(ui, kit, "appearance.reset_typography", false, |ui| {
                ui.horizontal(|ui| {
                    row_label(ui, kit, RESET_TYPOGRAPHY, Some(RESET_TYPOGRAPHY_HINT));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if kit_ui::button_with_icon(ui, kit, Kind::Secondary, Size::Small, Icon::Refresh, RESET_TYPOGRAPHY).clicked() {
                            out.push(settings.with_typography_reset());
                        }
                    });
                });
            });
        }
    });
    for next in out {
        change(acts, next);
    }
}

fn flash_target(ui: &egui::Ui) -> Option<String> {
    ui.ctx().data(|data| data.get_temp::<SearchFlash>(search_flash_key())).map(|flash| flash.target.to_owned())
}

fn reset_pages(ui: &mut egui::Ui, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    let confirming_id = egui::Id::new("settings reset pages confirming");
    let at_defaults = app.pages().at_defaults();
    let confirming = !at_defaults && ui.data(|data| data.get_temp::<bool>(confirming_id).unwrap_or(false));
    let mut next = confirming;
    block_heading(ui, kit, ANALYTICS_PAGES, None);
    panel_group(ui, kit, |ui| {
        settings_row(ui, kit, "appearance.pages", true, |ui| {
            ui.horizontal(|ui| {
                if confirming {
                    row_label(ui, kit, RESET_PAGES_TITLE, Some(RESET_PAGES_DETAIL));
                } else {
                    row_label(ui, kit, BUILT_IN_PAGES, Some(if at_defaults { PAGES_AT_DEFAULTS } else { BUILT_IN_PAGES_HINT }));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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
    });
    if next != confirming {
        ui.data_mut(|data| data.insert_temp(confirming_id, next));
    }
}

fn map(ui: &mut egui::Ui, kit: &Kit, app: &App, settings: &Settings, inputs: &crate::map_gear::Inputs<'_>, acts: &mut Vec<Act>) {
    use crate::map_gear as gear;
    use app_state::map_settings::{MapChange, MapScope};
    let c = &kit.c;
    section_header(ui, kit, "Map", "Graphics, sound and visual mods for every campaign’s maps, and how the app is drawn.");
    let map = &settings.map;
    let scoped = gear::Scoped::of(app, inputs, MapScope::Global);
    let mut out = Vec::new();
    block_heading(ui, kit, gear::GAME_SETTINGS, None);
    panel_group(ui, kit, |ui| {
        settings_row(ui, kit, "map.game", true, |ui| {
            let custom = scoped.own.overrides();
            let hint = format!(
                "{} Campaigns and map widgets can override each one.",
                if custom { "Some settings here differ from your game settings." } else { "Every setting follows your game settings until you change it here, except music, which starts off." }
            );
            ui.horizontal(|ui| {
                row_label(ui, kit, gear::GAME_SETTINGS, Some(&hint));
                if !custom {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(kit.text(gear::FOLLOWING_GAME, TypeRole::Label, c.quiet_ink));
                    });
                }
            });
            gear::reset_scope(ui, kit, &scoped, &gear::changed_groups(&scoped.own), acts);
            if let Some(why) = &inputs.game.why {
                kit_ui::notice(ui, kit, Severity::Warning, &format!("{} {why}", gear::GAME_UNREAD), None);
            }
            gear::failure_line(ui, kit, &scoped, acts);
        });
    });
    ui.add_space(c.settings_block_gap);
    block_heading(ui, kit, "Display", None);
    panel_group(ui, kit, |ui| {
        settings_row(ui, kit, "map.anti_aliasing", true, |ui| gear::samples_row(ui, kit, &scoped, dashboard_core::map_settings::sample_counts().as_deref(), acts));
        settings_row(ui, kit, "map.texture", false, |ui| gear::texture_row(ui, kit, &scoped, acts));
        let mut vsync = map.vsync;
        if switch_row(ui, kit, RowMeta { target_id: "map.vsync", first: false, label: "Vertical Sync", hint: Some("Synchronises every map to the display to reduce tearing.") }, &mut vsync) {
            let mut next = settings.clone();
            next.map.vsync = vsync;
            out.push(next);
        }
        frame_limit_row(ui, kit, settings, &mut out);
        let mut matched = map.map_scale.is_none();
        let match_label = format!("Match game ({}%)", app_state::settings::map_percent(inputs.game.map_scale));
        let match_hint = inputs.game.map_scale_note.as_deref().unwrap_or("Draws counters, map icons, labels and combat windows as large as the game shows them on this desktop, from its own display settings.");
        if switch_row(ui, kit, RowMeta { target_id: "map.map_scale", first: false, label: &match_label, hint: Some(match_hint) }, &mut matched) {
            let mut next = settings.clone();
            next.map.map_scale = (!matched).then(|| app_state::settings::map_percent(inputs.game.map_scale));
            out.push(next);
        }
        let scales = [
            Some(("map.interface_scale", "Interface Scale %", Some("Scale of the sidebar, header and settings."), map.interface_scale, app_state::settings::INTERFACE_SCALE, (|s: &mut Settings, v: u16| s.map.interface_scale = v) as fn(&mut Settings, u16))),
            map.map_scale.map(|scale| ("map.map_scale", "Map Interface Scale %", Some("Size of counters, map icons, labels, combat bubbles, the combat window and map tooltips."), scale, app_state::settings::MAP_SCALE, (|s: &mut Settings, v: u16| s.map.map_scale = Some(v)) as fn(&mut Settings, u16))),
        ];
        for (target_id, label, hint, value, range, set) in scales.into_iter().flatten() {
            let mut shown = f32::from(value);
            let readout = format!("{value}%");
            let meta = RowMeta { target_id, first: false, label, hint };
            let spec = SliderSpec { value: &mut shown, range, integer: true, readout: &readout };
            if slider_row(ui, kit, meta, None, spec) && shown.round() as u16 != value {
                let mut next = settings.clone();
                set(&mut next, shown.round() as u16);
                out.push(next);
            }
        }
    });
    ui.add_space(c.settings_block_gap);
    block_heading(ui, kit, "Quality", None);
    panel_group(ui, kit, |ui| {
        for (index, (switch, label)) in gear::QUALITY.iter().enumerate() {
            settings_row(ui, kit, "map.quality", index == 0, |ui| gear::switch_row(ui, kit, &scoped, *switch, label, acts));
        }
    });
    for (group, items) in gear::GROUPS {
        ui.add_space(c.settings_block_gap);
        block_heading(ui, kit, group, None);
        let target = match *group {
            "World" => "map.world",
            "Labels and Tooltips" => "map.labels",
            "Units" => "map.units",
            _ => "map.plans",
        };
        panel_group(ui, kit, |ui| {
            for (index, item) in items.iter().enumerate() {
                settings_row(ui, kit, target, index == 0, |ui| gear::switch_row(ui, kit, &scoped, item.switch, item.label, acts));
            }
            if *group == "Units" {
                settings_row(ui, kit, "map.counters", false, |ui| gear::counters_row(ui, kit, app, &scoped, acts));
            }
        });
    }
    ui.add_space(c.settings_block_gap);
    block_heading(ui, kit, gear::ADVANCED, Some(gear::PARTS_NOTE));
    panel_group(ui, kit, |ui| {
        for (index, (title, rows)) in gear::parts().enumerate() {
            settings_row(ui, kit, "map.advanced", index == 0, |ui| {
                kit_ui::group(ui, kit, title);
                for (switch, label) in rows {
                    gear::switch_row(ui, kit, &scoped, *switch, label, acts);
                }
            });
        }
    });
    ui.add_space(c.settings_block_gap);
    block_heading(ui, kit, gear::SOUND, Some(gear::SOUND_NOTE));
    panel_group(ui, kit, |ui| {
        for (index, (sound, label)) in gear::SOUNDS.iter().enumerate() {
            settings_row(ui, kit, "map.sound", index == 0, |ui| gear::volume_row(ui, kit, &scoped, *sound, label, acts));
        }
    });
    ui.add_space(c.settings_block_gap);
    block_heading(ui, kit, crate::map_mods::VISUAL_MODS, None);
    panel_group(ui, kit, |ui| {
        settings_row(ui, kit, "map.visual_mods", true, |ui| crate::map_mods::section(ui, kit, app, inputs, &scoped, acts));
    });
    ui.add_space(c.settings_block_gap);
    block_heading(ui, kit, "Map View", None);
    panel_group(ui, kit, |ui| {
        let mut fog = map.fog;
        if switch_row(ui, kit, RowMeta { target_id: "map.fog", first: true, label: gear::FOG_OF_WAR, hint: Some("Draw fog of war across unobserved territory, unless a campaign’s map says otherwise.") }, &mut fog) {
            acts.push(Act::app(AppEvent::MapChoice(MapScope::Global, MapChange::Fog(Some(fog)))));
        }
        for (target_id, label, hint, value, set) in [
            ("map.diagnostics", "Technical Overlay", Some(DIAGNOSTICS_OVERLAY_HINT), map.diagnostics, (|s: &mut Settings, v: bool| s.map.diagnostics = v) as fn(&mut Settings, bool)),
            ("map.muted", "Mute Map Audio", Some("Silence the sound and music the map plays."), map.muted, |s, v| s.map.muted = v),
        ] {
            let mut on = value;
            if switch_row(ui, kit, RowMeta { target_id, first: false, label, hint }, &mut on) {
                let mut next = settings.clone();
                set(&mut next, on);
                out.push(next);
            }
        }
    });
    for next in out {
        change(acts, next);
    }
}

pub const FRAME_LIMIT: &str = "Frame Rate Limit";
pub const FRAME_LIMIT_HINT: &str = "Use 1–1000, or leave empty for no limit.";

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
            row_label(ui, kit, FRAME_LIMIT, Some("Holds every map to at most this many evenly spaced frames a second. Empty draws as fast as the display and vertical sync allow."));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(kit.text("frames a second", TypeRole::Label, c.quiet_ink));
                let focused = ui.memory(|memory| memory.has_focus(id));
                let mut draft = if focused { ui.data(|data| data.get_temp::<String>(id)).unwrap_or_else(|| saved.clone()) } else { saved.clone() };
                let response = kit_ui::field(ui, kit, &mut draft, FRAME_LIMIT, id);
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

fn encoding(ui: &mut egui::Ui, kit: &Kit, settings: &Settings, encoders: Option<&str>, acts: &mut Vec<Act>) {
    use app_state::settings::ExportBackend;
    let c = &kit.c;
    ui.add_space(c.settings_block_gap);
    block_heading(ui, kit, EXPORT_ENCODING, None);
    #[derive(Clone, Copy, PartialEq)]
    enum Encoder {
        Auto,
        MediaFoundation,
        Ffmpeg,
    }
    let chosen = match &settings.export_backend {
        ExportBackend::Auto => Encoder::Auto,
        ExportBackend::MediaFoundation => Encoder::MediaFoundation,
        ExportBackend::Ffmpeg(_) => Encoder::Ffmpeg,
    };
    let path = match &settings.export_backend {
        ExportBackend::Ffmpeg(path) => path.clone(),
        _ => None,
    };
    panel_group(ui, kit, |ui| {
        let options = [(Encoder::Auto, "Automatic"), (Encoder::MediaFoundation, "Windows Media Foundation"), (Encoder::Ffmpeg, "FFmpeg")];
        choice_row(ui, kit, RowMeta { target_id: "export.encoder", first: true, label: ENCODER, hint: Some("Automatic tries Windows Media Foundation first, then FFmpeg.") }, chosen, &options, |picked| {
            let backend = match picked {
                Encoder::Auto => ExportBackend::Auto,
                Encoder::MediaFoundation => ExportBackend::MediaFoundation,
                Encoder::Ffmpeg => ExportBackend::Ffmpeg(path.clone()),
            };
            if backend != settings.export_backend {
                let mut next = settings.clone();
                next.export_backend = backend;
                change(acts, next);
            }
        });
        if chosen == Encoder::Ffmpeg {
            settings_row(ui, kit, "export.ffmpeg", false, |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = c.popover_gap;
                    row_label(ui, kit, FFMPEG_PATH, Some("Leave empty to use the ffmpeg found on this computer's PATH."));
                    let saved = path.as_ref().map(|path| path.display().to_string()).unwrap_or_default();
                    let id = egui::Id::new("export ffmpeg path");
                    let mut draft = ui.data(|data| data.get_temp::<(String, String)>(id)).filter(|(at, _)| *at == saved).map_or_else(|| saved.clone(), |(_, draft)| draft);
                    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), c.field_height.max(c.button_small_height)), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = c.button_gap;
                        if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, CHOOSE).clicked() {
                            acts.push(Act::PickEncoder);
                        }
                        let response = kit_ui::field(ui, kit, &mut draft, FFMPEG_PATH, id.with("field"));
                        if response.lost_focus() && draft.trim() != saved {
                            let typed = draft.trim();
                            let mut next = settings.clone();
                            next.export_backend = ExportBackend::Ffmpeg((!typed.is_empty()).then(|| PathBuf::from(typed)));
                            change(acts, next);
                        }
                    });
                    ui.data_mut(|data| data.insert_temp(id, (saved, draft)));
                });
            });
        }
        settings_row(ui, kit, "export.available", false, |ui| {
            ui.add(egui::Label::new(kit.text(encoders.unwrap_or(ENCODERS_PROBING), TypeRole::Label, c.quiet_ink)).wrap());
        });
    });
}

fn updates(ui: &mut egui::Ui, kit: &Kit) {
    let c = &kit.c;
    section_header(ui, kit, "Updates", "Application version and release channel.");
    block_heading(ui, kit, "Version and Channel", None);
    panel_group(ui, kit, |ui| {
        settings_row(ui, kit, "updates.channel", true, |ui| {
            ui.horizontal(|ui| {
                row_label(ui, kit, BUILT_IN, Some(NOT_BUILT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(kit.text(format!("v{}", env!("CARGO_PKG_VERSION")), TypeRole::Data, c.quiet_ink));
                });
            });
        });
    });
}

fn diagnostics_page(ui: &mut egui::Ui, kit: &Kit, app: &App, diagnostics: Option<&str>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    section_header(ui, kit, DIAGNOSTICS, "Active recording status and a copyable support report.");
    block_heading(ui, kit, "Recording", None);
    panel_group(ui, kit, |ui| {
        match app.campaigns().shown_role().zip(app.campaigns().shown()) {
            Some((role, (recording, branch))) => {
                let mut first = true;
                let row = |ui: &mut egui::Ui, target_id: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
                    settings_row(ui, kit, target_id, std::mem::take(&mut first), add);
                };
                crate::recording_diagnostics::rows(ui, kit, (role, recording, branch.id), row, acts);
            }
            None => settings_row(ui, kit, "diagnostics.recording", true, |ui| row_label(ui, kit, "Open Campaign", Some(crate::chrome::NO_CAMPAIGN))),
        }
    });
    ui.add_space(c.settings_block_gap);
    block_heading(ui, kit, "Report", None);
    panel_group(ui, kit, |ui| {
        settings_row(ui, kit, "diagnostics.report", true, |ui| {
            ui.horizontal(|ui| {
                row_label(ui, kit, DIAGNOSTICS, Some("Includes folders, theme settings, graphics state and cache size."));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if kit_ui::button_with_icon(ui, kit, Kind::Secondary, Size::Small, Icon::Copy, COPY).clicked() {
                        acts.push(Act::CopyDiagnostics);
                    }
                });
            });
        });
        settings_row(ui, kit, "diagnostics.report_text", false, |ui| {
            report(ui, kit, app.settings().value().typography.word_wrap, diagnostics.unwrap_or_default(), egui::Id::new("diagnostics report"));
        });
    });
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
    fn settings_sections_list_every_section_including_updates() {
        let sections: Vec<Section> = SECTIONS.iter().map(|(section, _)| *section).collect();
        assert_eq!(sections, vec![Section::Folders, Section::Appearance, Section::Graphics, Section::Updates, Section::Diagnostics]);
    }

    #[test]
    fn settings_search_matches_multi_word_queries_across_titles_keywords_and_sections() {
        assert!(matching_settings("").is_empty());
        assert!(matching_settings("   ").is_empty());
        let fog = matching_settings("fog map");
        assert!(fog.iter().any(|entry| entry.id == "map.fog" && entry.section == Section::Graphics));
        let glass = matching_settings("chrome translucency");
        assert!(glass.iter().any(|entry| entry.id == "appearance.chrome_glass" && entry.section == Section::Appearance));
        let steam = matching_settings("steam flags");
        assert!(steam.iter().any(|entry| entry.id == "folders.game" && entry.section == Section::Folders));
        let updates = matching_settings("release channel");
        assert!(updates.iter().any(|entry| entry.section == Section::Updates));
        assert!(matching_settings("nonexistent-xyz-setting").is_empty());
        assert!(matching_settings("reset pages").iter().any(|entry| entry.id == "appearance.pages" && entry.section == Section::Appearance));
    }

    #[test]
    fn appearance_resets_every_analytics_page_after_asking_and_only_off_the_defaults() {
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
                built_in_themes: vec![app_state::settings::DEFAULT_THEME.to_owned()],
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
        assert!(nodes.iter().any(|(label, disabled, _)| label == RESET_PAGES && *disabled), "at the defaults Reset pages is offered but disabled: {nodes:?}");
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

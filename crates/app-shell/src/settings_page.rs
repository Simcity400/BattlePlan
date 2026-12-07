use std::collections::BTreeMap;
use std::path::PathBuf;

use app_state::app::{App, AppEvent, Location, Section};
use app_state::document::{Save, SaveEvent};
use app_state::settings::{ChartMotion, FrameRate, Half, Motion, Settings, Theme, ThemeEvent};
use egui::Sense;
use scene_style::{SpaceRole, ThemeKind, TypeRole};
use taffy::prelude::*;

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, Severity, Size};
use crate::icons::Icon;
use crate::menu::{Kind as Mark, Look, Menu, build};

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
pub const SHOW_HIDDEN: &str = "Show Hidden Game Content";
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
    SettingEntry { id: "about.hidden", section: Section::About, title: SHOW_HIDDEN, keywords: "hidden ideas events regions keys game content debug" },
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

fn match_game_key() -> egui::Id {
    egui::Id::new("settings match game asked")
}

fn modal_id() -> egui::Id {
    egui::Id::new("settings modal")
}

fn nav_row(m: &mut Menu<'_>, id: egui::Id, icon: Icon, current: bool, add: impl FnOnce(&mut Menu<'_>)) -> egui::Response {
    let c = m.kit.c;
    let style = Style { min_size: taffy::Size { width: auto(), height: length(c.nav_row_height) }, padding: build::pad(c.nav_row_pad_x, 0.0), ..build::row(c.nav_row_gap) };
    let (response, ()) = m.hit(id, Look::Row { checked: current, danger: false }, Sense::click(), style, |m, _| {
        m.boxed(build::centred(build::fixed(c.nav_icon_size, c.nav_icon_size)), |m| m.icon(icon, c.nav_glyph_size, c.quiet_ink, false));
        m.boxed(build::grow(build::column(0.0)), add);
    });
    response
}

fn nav(m: &mut Menu<'_>, section: Section, height: f32, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let ctx = m.ctx();
    let mut query = ctx.data(|data| data.get_temp::<String>(search_query_key())).unwrap_or_default();
    let search = m.search(search_id(), &mut query, SEARCH_SETTINGS_LABEL, SEARCH_SETTINGS, "/");
    let field = &search.field;
    let results = matching_settings(&query);
    let mut selected = if search.cleared { 0 } else { ctx.data(|data| data.get_temp::<usize>(search_index_key())).unwrap_or(0) };
    if field.has_focus() && !results.is_empty() {
        ctx.memory_mut(|memory| memory.set_focus_lock_filter(search_id(), egui::EventFilter { vertical_arrows: true, escape: true, ..Default::default() }));
    }
    let (entered, escaped, down, up) = ctx.input(|input| (input.key_pressed(egui::Key::Enter), input.key_pressed(egui::Key::Escape), input.key_pressed(egui::Key::ArrowDown), input.key_pressed(egui::Key::ArrowUp)));
    let entered = entered && (field.has_focus() || field.lost_focus());
    if escaped && (field.has_focus() || field.lost_focus()) && !query.is_empty() {
        query.clear();
        field.surrender_focus();
        m.scope.consume_escape();
        selected = 0;
    }
    if results.is_empty() {
        selected = 0;
    } else {
        selected = selected.min(results.len() - 1);
        if field.has_focus() {
            if down {
                selected = (selected + 1) % results.len();
            } else if up {
                selected = (selected + results.len() - 1) % results.len();
            }
        }
    }
    m.space(c.sidebar_pad);
    let mut activate: Option<&'static SettingEntry> = None;
    if query.trim().is_empty() {
        for &(at, label) in SECTIONS {
            let response = nav_row(m, egui::Id::new(("settings nav", label)), section_icon(at), at == section, |m| m.label(label, c.nav_font, c.row_ink, false));
            response.widget_info(|| {
                let mut info = egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label);
                info.selected = Some(at == section);
                info
            });
            if response.clicked() && at != section {
                acts.push(Act::app(AppEvent::Go(Location::Settings(at))));
            }
        }
    } else {
        if entered && let Some(&entry) = results.get(selected) {
            activate = Some(entry);
        }
        if results.is_empty() {
            m.boxed(Style { padding: build::pad(c.nav_row_pad_x, m.kit.space(SpaceRole::Xs)), ..build::column(0.0) }, |m| m.wrapped(NO_SETTINGS_MATCH, c.nav_detail_font, c.quiet_ink));
        } else {
            m.scroll(egui::Id::new("settings search results"), height, |m| {
                for (index, &entry) in results.iter().enumerate() {
                    let response = nav_row(m, egui::Id::new(("settings result", entry.id)), section_icon(entry.section), index == selected, |m| {
                        m.label(entry.title, c.nav_font, c.row_ink, false);
                        m.label(section_label(entry.section), c.nav_detail_font, c.quiet_ink, false);
                    });
                    response.widget_info(|| {
                        let mut info = egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{} · {}", entry.title, section_label(entry.section)));
                        info.selected = Some(index == selected);
                        info
                    });
                    if response.clicked() {
                        activate = Some(entry);
                    }
                }
            });
        }
    }
    if let Some(entry) = activate {
        let now = ctx.input(|input| input.time);
        acts.push(Act::app(AppEvent::Go(Location::Settings(entry.section))));
        ctx.data_mut(|data| data.insert_temp(search_flash_key(), SearchFlash { target: entry.id, started_at: now, scrolled: false }));
        query.clear();
        selected = 0;
    }
    ctx.data_mut(|data| {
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
    crate::menu::modal::closed(ctx, modal_id());
}

fn hairline(m: &mut Menu<'_>, across: bool) {
    let c = m.kit.c;
    let size = if across { taffy::Size { width: auto(), height: length(c.control_stroke) } } else { taffy::Size { width: length(c.control_stroke), height: auto() } };
    m.add(Style { size, flex_shrink: 0.0, align_self: Some(AlignSelf::STRETCH), ..Default::default() }, Mark::Fill { role: c.divider_line, radius: 0.0, opacity: 1.0 });
}

pub fn modal(ctx: &egui::Context, kit: &Kit, app: &App, at: Section, inputs: &Inputs<'_>, drafts: &mut BTreeMap<Folder, String>, acts: &mut Vec<Act>) {
    let c = kit.c;
    let screen = ctx.content_rect();
    let fill = screen.width() < c.settings_modal_fill_below;
    let margin = c.settings_modal_margin;
    let size = if fill { screen.size() } else { egui::vec2((screen.width() - margin - margin).min(c.settings_modal_max_width), (screen.height() - margin - margin).min(c.settings_modal_max_height)) };
    let mut close = false;
    let shape = crate::menu::Modal { id: modal_id(), label: SETTINGS, width: size.x, height: Some(size.y), radius: (!fill).then_some(c.overlay_radius) };
    let out = crate::menu::modal(ctx, kit, &shape, |m| {
        let whole = Style { size: taffy::Size { width: auto(), height: length(size.y) }, align_items: AlignItems::STRETCH, ..build::row(0.0) };
        m.boxed(whole, |m| {
            let gap = m.kit.space(SpaceRole::Xs);
            let nav_width = if fill { c.settings_nav_compact_width } else { c.settings_nav_width };
            let side = Style { size: taffy::Size { width: length(nav_width), height: auto() }, padding: build::pad(c.settings_nav_pad, c.settings_nav_pad), ..build::column(gap) };
            let results = (size.y - c.settings_nav_pad - c.settings_nav_pad - c.catalogue_search_height - c.sidebar_pad).max(0.0);
            m.boxed(side, |m| nav(m, at, results, acts));
            hairline(m, false);
            m.boxed(build::grow(build::column(0.0)), |m| {
                let head = Style { size: taffy::Size { width: auto(), height: length(c.settings_modal_header_height) }, padding: build::pad(c.settings_modal_header_pad_x, 0.0), ..build::row(m.kit.space(SpaceRole::Xs)) };
                m.boxed(head, |m| {
                    m.text(SETTINGS, TypeRole::Body, c.quiet_ink);
                    m.icon(Icon::ChevronRight, c.nav_chevron_size, c.quiet_ink, false);
                    m.label(section_label(at), TypeRole::BodyStrong, c.overlay_ink, false);
                    close = m.ghost(egui::Id::new("settings close"), Icon::Close, CLOSE_SETTINGS, false, c.popover_action_size, c.popover_small_icon_size).clicked();
                });
                hairline(m, true);
                let body = (size.y - c.settings_modal_header_height - c.control_stroke).max(0.0);
                m.scroll(egui::Id::new(("settings page", at)), body, |m| page(m, app, at, inputs, drafts, size.x - nav_width - c.control_stroke, acts));
            });
        });
    });
    if close || out.dismissed {
        closed(ctx);
        acts.push(Act::app(AppEvent::Go(app.back())));
    }
}

fn section(m: &mut Menu<'_>, title: &str, actions: impl FnOnce(&mut Menu<'_>), add: impl FnOnce(&mut Menu<'_>)) {
    let c = m.kit.c;
    let head = Style { size: taffy::Size { width: auto(), height: length(c.settings_section_head_height) }, padding: taffy::Rect { left: length(m.kit.space(SpaceRole::Xs)), right: length(0.0), top: length(0.0), bottom: length(0.0) }, ..build::row(c.button_gap) };
    m.boxed(head, |m| {
        m.label(title, c.heading_font, c.overlay_ink, false);
        actions(m);
    });
    m.space(m.kit.space(SpaceRole::Sm));
    let radius = m.kit.tokens.radius.get(c.overlay_radius);
    let at = m.add(build::column(0.0), Mark::Plate { fill: Some((c.menu_control_band, 1.0)), line: Some((c.divider_line, 1.0)), width: c.control_stroke, radius });
    m.inside(at, add);
    m.space(c.settings_block_gap);
}

fn flash(m: &Menu<'_>, target_id: &str) -> Option<(f32, bool)> {
    let c = m.kit.c;
    let ctx = m.ctx();
    let flash = ctx.data(|data| data.get_temp::<SearchFlash>(search_flash_key())).filter(|flash| flash.target == target_id)?;
    let duration = f64::from(scene_style::Motion { duration_ms: c.search_flash_ms, easing: m.kit.tokens.motion.hover.easing }.seconds());
    let elapsed = (ctx.input(|input| input.time) - flash.started_at).max(0.0);
    if duration <= 0.0 || elapsed >= duration {
        ctx.data_mut(|data| data.remove::<SearchFlash>(search_flash_key()));
        return None;
    }
    ctx.request_repaint();
    let strength = if m.kit.reduced { 1.0 } else { (1.0 - (elapsed / duration) as f32).clamp(0.0, 1.0) };
    Some((strength, !flash.scrolled))
}

fn settings_row(m: &mut Menu<'_>, target_id: &str, first: bool, add: impl FnOnce(&mut Menu<'_>)) {
    let c = m.kit.c;
    if !first {
        hairline(m, true);
    }
    let shown = flash(m, target_id);
    let key = m.auto_id();
    let style = Style { min_size: taffy::Size { width: auto(), height: length(c.settings_row_min_height) }, padding: build::pad(c.settings_row_pad_x, c.settings_row_pad_y), justify_content: JustifyContent::CENTER, ..build::column(c.popover_compact_pad) };
    let kind = shown.map_or(Mark::Box, |(strength, _)| Mark::Fill { role: c.placeholder_band, radius: 0.0, opacity: strength });
    let at = m.keyed(key, style, kind);
    m.inside(at, add);
    if let Some((_, true)) = shown
        && m.reveal_key(key)
    {
        let ctx = m.ctx();
        ctx.data_mut(|data| {
            if let Some(mut flash) = data.get_temp::<SearchFlash>(search_flash_key()) {
                flash.scrolled = true;
                data.insert_temp(search_flash_key(), flash);
            }
        });
    }
}

pub(crate) fn row_label(m: &mut Menu<'_>, title: &str, hint: Option<&str>) {
    let c = m.kit.c;
    let style = Style { max_size: taffy::Size { width: length(c.settings_hint_max_width), height: auto() }, min_size: taffy::Size { width: auto(), height: auto() }, ..build::grow(build::column(c.popover_compact_pad)) };
    m.boxed(style, |m| {
        m.wrapped(title, TypeRole::BodyStrong, c.overlay_ink);
        if let Some(hint) = hint {
            m.wrapped(hint, TypeRole::Label, c.quiet_ink);
        }
    });
}

fn trailing(m: &mut Menu<'_>, control: impl FnOnce(&mut Menu<'_>)) {
    let c = m.kit.c;
    m.boxed(Style { justify_content: JustifyContent::FLEX_END, flex_shrink: 1.0, min_size: taffy::Size { width: length(0.0), height: auto() }, ..build::row(c.button_gap) }, control);
}

fn row(m: &mut Menu<'_>, target_id: &str, first: bool, title: &str, control: impl FnOnce(&mut Menu<'_>)) {
    settings_row(m, target_id, first, |m| {
        let gap = m.kit.c.menu_row_gap;
        m.row(gap, |m| {
            row_label(m, title, None);
            m.filler();
            trailing(m, control);
        });
    });
}

fn status(m: &mut Menu<'_>, text: &str) {
    let ink = m.kit.c.quiet_ink;
    m.text(text, TypeRole::Body, ink);
}

fn note(m: &mut Menu<'_>, text: &str) {
    let ink = m.kit.c.quiet_ink;
    m.wrapped(text, TypeRole::Label, ink);
}

fn path_field(m: &mut Menu<'_>, id: egui::Id, draft: &mut String, name: &str, placeholder: &str) -> egui::Response {
    let width = m.kit.c.settings_path_width;
    m.boxed(Style { size: taffy::Size { width: length(width), height: auto() }, flex_shrink: 1.0, min_size: taffy::Size { width: length(0.0), height: auto() }, ..build::row(0.0) }, |m| m.field(id, draft, name, placeholder, None))
}

fn page_pad(c: &scene_style::ChromeStyle, width: f32) -> f32 {
    if width <= c.settings_narrow_below { c.settings_narrow_pad_x } else { c.page_pad_x }
}

fn row_room(c: &scene_style::ChromeStyle, width: f32) -> f32 {
    let pad_x = page_pad(c, width);
    (width - pad_x - pad_x).min(c.settings_max_width) - c.settings_row_pad_x - c.settings_row_pad_x - c.control_stroke - c.control_stroke
}

fn page(m: &mut Menu<'_>, app: &App, at: Section, inputs: &Inputs<'_>, drafts: &mut BTreeMap<Folder, String>, width: f32, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let settings = app.settings().value();
    let pad_x = page_pad(&c, width);
    let outer = Style { padding: taffy::Rect { left: length(pad_x), right: length(pad_x), top: length(pad_x), bottom: length(c.settings_pad_bottom) }, align_items: AlignItems::CENTER, ..build::column(0.0) };
    m.boxed(outer, |m| {
        let inner = Style { size: taffy::Size { width: percent(1.0), height: auto() }, max_size: taffy::Size { width: length(c.settings_max_width), height: auto() }, ..build::column(0.0) };
        m.boxed(inner, |m| {
            if let Save::Failed { why, .. } = app.settings().state() {
                if m.notice(Severity::Error, &format!("Couldn’t save your settings: {why}"), Some(crate::chrome::TRY_AGAIN)) {
                    acts.push(Act::app(AppEvent::SettingsWrite(SaveEvent::Retry)));
                }
                m.space(c.settings_row_pad_x);
            }
            match at {
                Section::Folders => folders(m, app, drafts, acts),
                Section::Appearance => appearance(m, app, settings, row_room(&c, width), acts),
                Section::Map => map(m, app, settings, inputs.map, acts),
                Section::About => about(m, app, settings, inputs, acts),
            }
        });
    });
}

pub fn for_this_session(path: &std::path::Path) -> String {
    format!("This session uses “{}”, given when BattlePlan was started. The folder saved here is used the next time.", path.display())
}

fn folder_row(m: &mut Menu<'_>, app: &App, folder: Folder, first: bool, drafts: &mut BTreeMap<Folder, String>, acts: &mut Vec<Act>) {
    let settings = app.settings().value();
    let session = app.session();
    settings_row(m, folder.search_id(), first, |m| {
        let saved = folder.get(settings).map(|path| path.display().to_string()).unwrap_or_default();
        let gap = m.kit.c.menu_row_gap;
        m.row(gap, |m| {
            row_label(m, folder.label(), None);
            m.filler();
            trailing(m, |m| {
                let id = egui::Id::new(("folder", folder));
                let focused = m.ctx().memory(|memory| memory.has_focus(id));
                let draft = drafts.entry(folder).or_insert_with(|| saved.clone());
                if !focused && *draft != saved {
                    draft.clone_from(&saved);
                }
                let response = path_field(m, id, draft, folder.label(), NONE_CHOSEN);
                if response.lost_focus() && draft.trim() != saved {
                    let typed = draft.trim();
                    change(acts, folder.with(settings, (!typed.is_empty()).then(|| PathBuf::from(typed))));
                }
                let choose = m.button_as(id.with("choose"), Kind::Secondary, Size::Small, None, CHOOSE, true);
                if kit_ui::on_hover_tooltip(choose, &m.kit, &format!("Choose the {}", folder.label().to_lowercase()), false).clicked() {
                    acts.push(Act::PickFolder(folder));
                }
            });
        });
        let given = match folder {
            Folder::Game => session.game.as_ref(),
            Folder::User => session.user.as_ref(),
            Folder::Recordings => session.recordings.as_ref(),
        };
        if let Some(path) = given {
            note(m, &for_this_session(path));
        }
    });
}

fn folders(m: &mut Menu<'_>, app: &App, drafts: &mut BTreeMap<Folder, String>, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let resolved = app.folders();
    if resolved.game.is_none() || resolved.user.is_none() {
        m.accent_note(Icon::Sparkle, WELCOME);
        m.space(c.settings_block_gap);
    }
    section(m, "Game", |_| {}, |m| {
        folder_row(m, app, Folder::Game, true, drafts, acts);
        folder_row(m, app, Folder::User, false, drafts, acts);
        settings_row(m, "folders.detect", false, |m| {
            trailing(m, |m| {
                if m.button_as(egui::Id::new("detect folders"), Kind::Secondary, Size::Small, Some(Icon::Search), DETECT_FOLDERS, true).clicked() {
                    acts.push(Act::DetectFolders);
                }
            });
        });
    });
    section(m, "Recordings", |_| {}, |m| folder_row(m, app, Folder::Recordings, true, drafts, acts));
}

pub fn choice<T: PartialEq + Copy>(m: &mut Menu<'_>, id: egui::Id, current: T, options: &[(T, &str)], mut set: impl FnMut(T)) {
    let labels: Vec<&str> = options.iter().map(|(_, name)| *name).collect();
    let selected = options.iter().position(|(value, _)| *value == current);
    if let Some(at) = m.segments(id, &labels, &[], selected, false)
        && let Some((value, _)) = options.get(at)
        && *value != current
    {
        set(*value);
    }
}

fn select<T: PartialEq + Clone>(m: &mut Menu<'_>, id: egui::Id, label: &str, current: &T, options: &[(T, String)]) -> Option<T> {
    let width = m.kit.c.settings_select_width;
    m.select(id, label, current, options, width)
}

fn slider(m: &mut Menu<'_>, id: egui::Id, label: &str, value: u16, range: std::ops::RangeInclusive<f32>) -> Option<u16> {
    let c = m.kit.c;
    let mut shown = f64::from(value);
    let response = m.slider(id, &mut shown, f64::from(*range.start())..=f64::from(*range.end()), 1.0, c.settings_slider_width, label);
    let readout = Style { min_size: taffy::Size { width: length(c.settings_readout_width), height: auto() }, justify_content: JustifyContent::FLEX_END, ..build::row(0.0) };
    m.boxed(readout, |m| m.text(&format!("{}%", shown.round()), TypeRole::Data, c.quiet_ink));
    (response.changed() && shown.round() as u16 != value).then_some(shown.round() as u16)
}

fn switch(m: &mut Menu<'_>, id: &str, value: bool, label: &str) -> Option<bool> {
    let mut on = value;
    m.switch(egui::Id::new(("settings switch", id)), &mut on, label).changed().then_some(on)
}

fn appearance(m: &mut Menu<'_>, app: &App, settings: &Settings, room: f32, acts: &mut Vec<Act>) {
    let look = &settings.appearance;
    let with = |edit: &dyn Fn(&mut Settings)| {
        let mut next = settings.clone();
        edit(&mut next);
        next
    };
    let mut out = Vec::new();
    section(m, "Colour Scheme", |_| {}, |m| {
        settings_row(m, "appearance.scheme", true, |m| crate::theme_library::scheme_tiles(m, settings, &mut out));
    });
    let mut asked = Vec::new();
    section(
        m,
        "Themes",
        |m| {
            if m.button_as(egui::Id::new("import theme"), Kind::Secondary, Size::Small, None, IMPORT_THEME, true).clicked() {
                asked.push(Act::PickTheme);
            }
            if m.button_as(egui::Id::new("new theme"), Kind::Secondary, Size::Small, Some(Icon::Plus), NEW_THEME, true).clicked() {
                let mut draft = app_state::look::built_in_theme(app_state::look::reference());
                draft.id = settings.free_theme_id();
                draft.name = settings.free_theme_name(NEW_THEME);
                asked.push(Act::app(AppEvent::Theme(ThemeEvent::Begin { base: None, draft, half: editing_half(&m.kit) })));
            }
        },
        |m| {
            settings_row(m, "appearance.themes", true, |m| crate::theme_library::library(m, settings, room, &mut out, acts));
            files_status(m, app, acts);
        },
    );
    acts.extend(asked);
    section(m, "Motion", |_| {}, |m| {
        row(m, "appearance.motion", true, "Motion", |m| choice(m, egui::Id::new("settings motion"), look.motion, &[(Motion::System, "System"), (Motion::Full, "Full"), (Motion::Reduced, "Reduced")], |motion| out.push(with(&|s| s.appearance.motion = motion))));
        row(m, "appearance.chart_motion", false, "Chart Motion", |m| {
            choice(m, egui::Id::new("settings chart motion"), look.chart_motion, &[(ChartMotion::Snappy, "Snappy"), (ChartMotion::Smooth, "Smooth"), (ChartMotion::Cinematic, "Cinematic")], |motion| out.push(with(&|s| s.appearance.chart_motion = motion)));
        });
        row(m, "appearance.frame_rate", false, "Playback Frame Rate", |m| {
            choice(m, egui::Id::new("settings frame rate"), look.frame_rate, &[(FrameRate::Thirty, "30"), (FrameRate::Sixty, "60"), (FrameRate::HundredTwenty, "120"), (FrameRate::Uncapped, UNCAPPED)], |rate| out.push(with(&|s| s.appearance.frame_rate = rate)));
        });
    });
    section(m, "Text", |_| {}, |m| {
        row(m, "appearance.font_size", true, FONT_SIZE, |m| {
            let range = app_state::settings::TEXT_SIZE;
            let sizes: Vec<(u8, String)> = ((range.start().round() as u8)..=(range.end().round() as u8)).map(|size| (size, format!("{size} px"))).collect();
            if let Some(size) = select(m, egui::Id::new("settings font size"), FONT_SIZE, &settings.typography.size, &sizes) {
                out.push(with(&|s| s.typography.size = size));
            }
        });
        row(m, "appearance.word_wrap", false, WORD_WRAP, |m| {
            if let Some(wrap) = switch(m, "word wrap", settings.typography.word_wrap, WORD_WRAP) {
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

fn files_status(m: &mut Menu<'_>, app: &App, acts: &mut Vec<Act>) {
    use app_state::files::Files;
    match app.files().state() {
        Files::Idle => {}
        Files::Busy { .. } => settings_row(m, "appearance.file_status", false, |m| {
            let gap = m.kit.c.button_gap;
            m.row(gap, |m| {
                status(m, WORKING);
                if m.button_as(egui::Id::new("cancel file"), Kind::Quiet, Size::Small, None, CANCEL_FILE, true).clicked() {
                    acts.push(Act::app(AppEvent::Files(app_state::files::FilesEvent::Cancel)));
                }
            });
        }),
        Files::Failed { why, .. } => settings_row(m, "appearance.file_status", false, |m| {
            if m.notice(Severity::Error, why, Some(crate::chrome::DISMISS)) {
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

fn chooser(m: &mut Menu<'_>, id: egui::Id, label: &str, add: impl FnOnce(&mut Menu<'_>)) {
    let trigger = m.button_as(id.with("trigger"), Kind::Secondary, Size::Small, None, CHOOSE, true);
    trigger.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Choose {label}")));
    let ctx = m.ctx();
    if trigger.clicked() {
        kit_ui::popover_toggle(&ctx, id, Some(trigger.id));
    }
    if !kit_ui::popover_is_open(&ctx, id) {
        return;
    }
    let c = m.kit.c;
    let config = kit_ui::PopoverConfig::new(id, kit_ui::AnchorRect::of(trigger.rect), label).align(kit_ui::PopoverAlign::End).width(c.widget_settings_width).max_height(c.sub_popover_max_height).opener(kit_ui::popover_opener(&ctx, id));
    let out = crate::menu::popover(&ctx, &m.kit, config, |m| {
        let c = m.kit.c;
        m.boxed(Style { padding: build::pad(c.menu_row_pad_x, 0.0), ..build::column(c.popover_gap) }, add);
    });
    if out.closed {
        kit_ui::popover_close(&ctx, id, true);
    }
}

fn map(m: &mut Menu<'_>, app: &App, settings: &Settings, inputs: &crate::map_gear::Inputs<'_>, acts: &mut Vec<Act>) {
    use crate::map_gear as gear;
    use app_state::map_settings::{MapChange, MapScope};
    let map = &settings.map;
    let scoped = gear::Scoped::of(app, inputs, MapScope::Global);
    let mut out = Vec::new();
    section(m, gear::GAME_SETTINGS, |_| {}, |m| {
        settings_row(m, "map.game", true, |m| {
            let following = !scoped.own.overrides();
            let ctx = m.ctx();
            let gap = m.kit.c.menu_row_gap;
            m.row(gap, |m| {
                row_label(m, MATCH_GAME, None);
                m.filler();
                let mut on = following;
                if m.dimmed(following, |m| m.switch(egui::Id::new("settings match game"), &mut on, MATCH_GAME)).changed() && on {
                    ctx.data_mut(|data| data.insert_temp(match_game_key(), true));
                }
            });
            let asked = ctx.data(|data| data.get_temp::<bool>(match_game_key()).unwrap_or(false));
            if asked && !following {
                gear::reset_scope(m, &scoped, &gear::changed_groups(&scoped.own), acts);
            }
            if following {
                ctx.data_mut(|data| data.remove::<bool>(match_game_key()));
            }
            gear::failure_line(m, &scoped, acts);
        });
        if let Some(why) = &inputs.game.why {
            settings_row(m, "map.game_unread", false, |m| {
                m.notice(Severity::Warning, &format!("{} {why}", gear::GAME_UNREAD), None);
            });
        }
    });
    section(m, "Display", |_| {}, |m| {
        settings_row(m, "map.anti_aliasing", true, |m| gear::samples_row(m, &scoped, dashboard_core::map_settings::sample_counts().as_deref(), acts));
        settings_row(m, "map.texture", false, |m| gear::texture_row(m, &scoped, acts));
        row(m, "map.vsync", false, "Vertical Sync", |m| {
            if let Some(vsync) = switch(m, "vsync", map.vsync, "Vertical Sync") {
                let mut next = settings.clone();
                next.map.vsync = vsync;
                out.push(next);
            }
        });
        frame_limit_row(m, settings, &mut out);
        let scales = [
            Some(("map.interface_scale", "Interface Scale", map.interface_scale, app_state::settings::INTERFACE_SCALE, (|s: &mut Settings, v: u16| s.map.interface_scale = v) as fn(&mut Settings, u16))),
            map.map_scale.map(|scale| ("map.map_scale", "Map Interface Scale", scale, app_state::settings::MAP_SCALE, (|s: &mut Settings, v: u16| s.map.map_scale = Some(v)) as fn(&mut Settings, u16))),
        ];
        for (target_id, label, value, range, set) in scales.into_iter().flatten() {
            row(m, target_id, false, label, |m| {
                if let Some(picked) = slider(m, egui::Id::new(("settings scale", target_id)), label, value, range) {
                    let mut next = settings.clone();
                    set(&mut next, picked);
                    out.push(next);
                }
            });
        }
        row(m, "map.map_scale", false, MATCH_GAME_SCALE, |m| {
            if let Some(matched) = switch(m, "match map scale", map.map_scale.is_none(), MATCH_GAME_SCALE) {
                let mut next = settings.clone();
                next.map.map_scale = (!matched).then(|| app_state::settings::map_percent(inputs.game.map_scale));
                out.push(next);
            }
        });
    });
    section(m, "Quality", |_| {}, |m| {
        for (index, (switch, label)) in gear::QUALITY.iter().enumerate() {
            settings_row(m, "map.quality", index == 0, |m| gear::switch_row(m, &scoped, *switch, label, acts));
        }
    });
    section(m, gear::SOUND, |_| {}, |m| {
        for (index, (sound, label)) in gear::SOUNDS.iter().enumerate() {
            settings_row(m, "map.sound", index == 0, |m| gear::volume_row(m, &scoped, *sound, label, acts));
        }
    });
    section(m, MAP_LAYERS, |_| {}, |m| {
        for (index, (group, items)) in gear::GROUPS.iter().enumerate() {
            let (on, all) = layers_count(&scoped, items.iter().map(|item| item.switch));
            row(m, "map.layers", index == 0, group, |m| {
                status(m, &format!("{on} Of {all} On"));
                chooser(m, egui::Id::new(("settings map layers", index)), group, |m| {
                    for item in *items {
                        gear::switch_row(m, &scoped, item.switch, item.label, acts);
                    }
                    if *group == "Units" {
                        gear::counters_row(m, app, &scoped, acts);
                    }
                });
            });
        }
        let (on, all) = layers_count(&scoped, gear::parts().flat_map(|(_, rows)| rows.iter().map(|(switch, _)| *switch)));
        row(m, "map.layers", false, MAP_PARTS, |m| {
            status(m, &format!("{on} Of {all} On"));
            chooser(m, egui::Id::new("settings map parts"), MAP_PARTS, |m| {
                m.note(gear::PARTS_NOTE);
                for (title, rows) in gear::parts() {
                    m.group(title);
                    for (switch, label) in rows {
                        gear::switch_row(m, &scoped, *switch, label, acts);
                    }
                }
            });
        });
    });
    section(m, crate::map_mods::VISUAL_MODS, |_| {}, |m| {
        row(m, "map.visual_mods", true, MODS_FOR_ART, |m| {
            status(m, &crate::map_mods::count(crate::map_mods::chosen(&scoped).len()));
            chooser(m, egui::Id::new("settings visual mods"), MODS_FOR_ART, |m| crate::map_mods::section(m, inputs, &scoped, acts));
        });
    });
    section(m, "Map View", |_| {}, |m| {
        row(m, "map.fog", true, "Fog Of War", |m| {
            if let Some(fog) = switch(m, "fog", map.fog, "Fog Of War") {
                acts.push(Act::app(AppEvent::MapChoice(MapScope::Global, MapChange::Fog(Some(fog)))));
            }
        });
        for (target_id, label, value, set) in [
            ("map.muted", "Mute Map Audio", map.muted, (|s: &mut Settings, v: bool| s.map.muted = v) as fn(&mut Settings, bool)),
            ("map.diagnostics", "Technical Overlay", map.diagnostics, |s, v| s.map.diagnostics = v),
        ] {
            row(m, target_id, false, label, |m| {
                if let Some(on) = switch(m, target_id, value, label) {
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

fn frame_limit_row(m: &mut Menu<'_>, settings: &Settings, out: &mut Vec<Settings>) {
    let c = m.kit.c;
    let saved = settings.map.frame_limit.map(|limit| limit.to_string()).unwrap_or_default();
    let id = egui::Id::new("map frame limit");
    let invalid_id = id.with("invalid");
    let ctx = m.ctx();
    settings_row(m, "map.frame_limit", false, |m| {
        m.row(c.menu_row_gap, |m| {
            row_label(m, FRAME_LIMIT, None);
            m.filler();
            let focused = ctx.memory(|memory| memory.has_focus(id));
            let mut draft = if focused { ctx.data(|data| data.get_temp::<String>(id)).unwrap_or_else(|| saved.clone()) } else { saved.clone() };
            let response = m.boxed(Style { size: taffy::Size { width: length(c.settings_hex_width), height: auto() }, ..build::row(0.0) }, |m| m.field(id, &mut draft, FRAME_LIMIT, NO_LIMIT, None));
            ctx.data_mut(|data| data.insert_temp(id, draft.clone()));
            if response.lost_focus() {
                match frame_limit(&draft) {
                    Some(limit) => {
                        ctx.data_mut(|data| data.remove::<bool>(invalid_id));
                        if limit != settings.map.frame_limit {
                            let mut next = settings.clone();
                            next.map.frame_limit = limit;
                            out.push(next);
                        }
                    }
                    None => ctx.data_mut(|data| {
                        data.insert_temp(invalid_id, true);
                    }),
                }
            }
        });
        if ctx.data(|data| data.get_temp::<bool>(invalid_id)).unwrap_or(false) {
            note(m, FRAME_LIMIT_HINT);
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

fn about(m: &mut Menu<'_>, app: &App, settings: &Settings, inputs: &Inputs<'_>, acts: &mut Vec<Act>) {
    use app_state::settings::{Channel, ExportBackend};
    #[derive(Clone, Copy, PartialEq)]
    enum Encoder {
        Auto,
        MediaFoundation,
        Ffmpeg,
    }
    let mut out = Vec::new();
    section(m, "Version And Channel", |_| {}, |m| {
        row(m, "about.version", true, "Version", |m| status(m, env!("CARGO_PKG_VERSION")));
        row(m, "about.channel", false, "Channel", |m| {
            let options = [(Channel::Stable, "Stable".to_owned()), (Channel::Nightly, "Nightly".to_owned())];
            if let Some(channel) = select(m, egui::Id::new("settings channel"), "Channel", &settings.channel, &options) {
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
    section(m, EXPORT_ENCODING, |_| {}, |m| {
        row(m, "export.encoder", true, ENCODER, |m| {
            let options = [(Encoder::Auto, "Automatic".to_owned()), (Encoder::MediaFoundation, "Windows Media Foundation".to_owned()), (Encoder::Ffmpeg, "FFmpeg".to_owned())];
            if let Some(picked) = select(m, egui::Id::new("settings encoder"), ENCODER, &chosen, &options) {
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
            row(m, "export.ffmpeg", false, FFMPEG_PATH, |m| {
                let saved = path.as_ref().map(|path| path.display().to_string()).unwrap_or_default();
                let id = egui::Id::new("export ffmpeg path");
                let ctx = m.ctx();
                let mut draft = ctx.data(|data| data.get_temp::<(String, String)>(id)).filter(|(at, _)| *at == saved).map_or_else(|| saved.clone(), |(_, draft)| draft);
                let response = path_field(m, id.with("field"), &mut draft, FFMPEG_PATH, FOUND_ON_PATH);
                if response.lost_focus() && draft.trim() != saved {
                    let typed = draft.trim();
                    let mut next = settings.clone();
                    next.export_backend = ExportBackend::Ffmpeg((!typed.is_empty()).then(|| PathBuf::from(typed)));
                    out.push(next);
                }
                ctx.data_mut(|data| data.insert_temp(id, (saved, draft)));
                if m.button_as(id.with("choose"), Kind::Secondary, Size::Small, None, CHOOSE, true).clicked() {
                    acts.push(Act::PickEncoder);
                }
            });
        }
        settings_row(m, "export.available", false, |m| note(m, inputs.encoders.unwrap_or(ENCODERS_PROBING)));
    });
    section(m, "Pages", |_| {}, |m| {
        reset_pages(m, app, acts);
        row(m, "about.hidden", false, SHOW_HIDDEN, |m| {
            if let Some(shown) = switch(m, "show hidden game content", settings.show_hidden, SHOW_HIDDEN) {
                let mut next = settings.clone();
                next.show_hidden = shown;
                out.push(next);
            }
        });
    });
    section(m, DIAGNOSTICS, |_| {}, |m| {
        match app.campaigns().shown_role().zip(app.campaigns().shown()) {
            Some((role, (recording, branch))) => {
                let mut first = true;
                let row = |m: &mut Menu<'_>, target_id: &str, add: &mut dyn FnMut(&mut Menu<'_>)| settings_row(m, target_id, std::mem::take(&mut first), add);
                crate::recording_diagnostics::rows(m, (role, recording, branch.id), row, acts);
            }
            None => row(m, "diagnostics.recording", true, "Recording", |m| status(m, NO_CAMPAIGN_OPEN)),
        }
        row(m, "diagnostics.report", false, SUPPORT_REPORT, |m| {
            if m.button_as(egui::Id::new("copy report"), Kind::Secondary, Size::Small, Some(Icon::Copy), COPY_REPORT, true).clicked() {
                acts.push(Act::CopyDiagnostics);
            }
        });
        if let Some(text) = inputs.diagnostics {
            let wrap = settings.typography.word_wrap;
            settings_row(m, "diagnostics.report_text", false, |m| {
                let kit = m.kit.clone();
                m.slot(egui::Id::new("diagnostics report slot"), |ui| report(ui, &kit, wrap, text, egui::Id::new("diagnostics report")));
            });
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

fn reset_pages(m: &mut Menu<'_>, app: &App, acts: &mut Vec<Act>) {
    let confirming_id = egui::Id::new("settings reset pages confirming");
    let ctx = m.ctx();
    let at_defaults = app.pages().at_defaults();
    let confirming = !at_defaults && ctx.data(|data| data.get_temp::<bool>(confirming_id).unwrap_or(false));
    let mut next = confirming;
    settings_row(m, "about.pages", true, |m| {
        let gap = m.kit.c.menu_row_gap;
        m.row(gap, |m| {
            if confirming {
                row_label(m, RESET_PAGES_TITLE, Some(RESET_PAGES_DETAIL));
            } else {
                row_label(m, BUILT_IN_PAGES, None);
            }
            m.filler();
            trailing(m, |m| {
                if confirming {
                    if m.button_as(confirming_id.with("cancel"), Kind::Secondary, Size::Small, None, CANCEL, true).clicked() {
                        next = false;
                    }
                    if m.button_as(confirming_id.with("reset"), Kind::Danger, Size::Small, None, RESET_PAGES, true).clicked() {
                        acts.push(Act::app(AppEvent::Pages(app_state::pages::PagesEvent::ResetPages)));
                        next = false;
                    }
                } else if m.button_as(confirming_id.with("ask"), Kind::Secondary, Size::Small, None, RESET_PAGES, !at_defaults).clicked() {
                    next = true;
                }
            });
        });
    });
    if next != confirming {
        ctx.data_mut(|data| data.insert_temp(confirming_id, next));
    }
}

pub fn prompt(ctx: &egui::Context, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    use app_state::leaving::{Leaving, LeavingEvent};
    let leave = |event| Act::app(AppEvent::Leaving(event));
    let asking = match app.leaving() {
        Leaving::Asking { .. } => true,
        Leaving::Finishing { .. } => false,
        Leaving::Staying | Leaving::Going { .. } => return,
    };
    let Some(prompt) = app.prompt() else { return };
    let id = egui::Id::new(if asking { "leave prompt" } else { "leave finishing" });
    let out = crate::menu::modal::dialog(ctx, kit, id, prompt.title, |m| {
        note(m, &prompt.detail);
        m.buttons(|m| {
            if m.button_as(id.with("keep"), Kind::Secondary, Size::Regular, None, prompt.keep, true).clicked() {
                acts.push(leave(LeavingEvent::Stay));
            }
            if asking && m.button_as(id.with("discard"), Kind::Danger, Size::Regular, None, prompt.discard, true).clicked() {
                acts.push(leave(LeavingEvent::Discard));
            }
            if asking && prompt.save && m.button_as(id.with("save"), Kind::Primary, Size::Regular, None, "Save", true).clicked() {
                acts.push(leave(LeavingEvent::Save));
            }
        });
    });
    if out.dismissed {
        acts.push(leave(LeavingEvent::Stay));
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
    fn the_theme_grid_drops_columns_before_it_squeezes_names() {
        use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
        let scale = Scale::new(1.0).expect("a unit scale");
        let kit = Kit::new(&Tokens::resolve(Theme::built_in(Mode::Light), scale), &FamilyStyles::at(scale), true);
        let c = &kit.c;
        let shown = |window: f32| {
            let fill = window < c.settings_modal_fill_below;
            let modal = if fill { window } else { (window - c.settings_modal_margin - c.settings_modal_margin).min(c.settings_modal_max_width) };
            let nav = if fill { c.settings_nav_compact_width } else { c.settings_nav_width };
            crate::theme_library::columns(&kit, row_room(c, modal - nav - c.control_stroke))
        };
        assert_eq!(shown(1600.0), 3);
        assert_eq!(shown(680.0), 2, "a full-window Settings at 680 px keeps two named columns");
        assert_eq!(shown(360.0), 1);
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
            let shape = crate::menu::Modal { id: egui::Id::new("reset pages test"), label: "Reset Pages Test", width: 600.0, height: None, radius: None };
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                let _ = crate::menu::modal(ui.ctx(), &kit, &shape, |m| reset_pages(m, app, &mut acts));
            });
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

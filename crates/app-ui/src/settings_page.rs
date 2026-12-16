use std::collections::BTreeMap;
use std::path::PathBuf;

use app_state::app::{App, AppEvent, Location, MapPage, Section};
use app_state::settings::{ChartMotion, FrameRate, Half, Motion, Settings, Theme, ThemeEvent};
use scene_style::{Mode, SpaceRole, ThemeKind, TypeRole};
use taffy::prelude::*;

use crate::chrome::Act;
use crate::components::{self as kit_ui, ConfirmChoice, Confirmation, Kind, Kit, Size};
use crate::icons::Icon;
pub use crate::menu::{eased, since};
use crate::components::Availability;
pub use crate::menu::build::Height;
use crate::menu::build::{Segments, Steps};
use crate::menu::{Kind as Mark, Menu, build};

pub const CHOOSE: &str = "Choose…";
pub use app_base::chrome_host::{EXPORT_THEME, Encoders, IMPORT_THEME, STORE_IMAGE};
pub const NEW_THEME: &str = "New Theme";
pub const DELETE_THEME: &str = "Delete";
pub const DELETE_THEME_TITLE: &str = "Delete this theme?";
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
pub use app_base::chrome_host::FFMPEG_PATH;
pub const NONE_CHOSEN: &str = "None Chosen";
pub const FOUND_ON_PATH: &str = "Found On This Computer";
pub const YOURS: &str = "Yours";
pub const CUSTOM: &str = "Custom";
pub const BUILT_IN_GROUP: &str = "Built In";
pub const SIGNATURE: &str = "Signature";
pub const COPY_SUFFIX: &str = "Copy";
pub const MATCH_GAME: &str = "Match The Game Settings";
pub const MATCH_GAME_SCALE: &str = "Match The Game’s Map Scale";
pub const MODS_FOR_ART: &str = "Mods Used For Map Art";
pub const NO_CAMPAIGN_OPEN: &str = "No Campaign Open";
pub const COPY_REPORT: &str = "Copy Report";
pub const SHOW_REPORT: &str = "Show Report";
pub const HIDE_REPORT: &str = "Hide Report";
pub const SUPPORT_REPORT: &str = "Support Report";
pub const DIAGNOSTICS: &str = "Diagnostics";
pub const DATA: &str = "Data";
pub const RESET_PAGES: &str = "Reset Pages";
pub const BUILT_IN_PAGES: &str = "Built-In Pages";
pub const RESET_PAGES_TITLE: &str = "Reset every analytics page?";
pub const CANCEL: &str = "Cancel";
pub const UNCAPPED: &str = "Uncapped";
pub const FONT_SIZE: &str = "Font Size";
pub const WORD_WRAP: &str = "Word Wrapping";
pub const SMOOTH_NUMBERS: &str = "Smooth Number Transitions";
pub const LARGER_TEXT: &str = "Use Interface Scale for sizes outside 12–20 px.";
pub const INTERFACE_SCALE: &str = "Interface Scale";
pub const INTERFACE_NOTE: &str = "For map controls, use Map › Graphics › Map Interface Scale.";
pub const NEEDS_LARGER_WINDOW: &str = "Needs a larger window";

pub const SHOW_HIDDEN: &str = "Show Hidden Game Content";
pub const DESIGNERS_UNLOCKED_ONLY: &str = "Limit Designers To The Country's Unlocks";
pub const FRAME_LIMIT: &str = "Frame Rate Limit";
pub const NO_LIMIT: &str = "No Limit";
pub const FPS: &str = "FPS";
pub const RECORDING: &str = "Recording";
pub const HISTORY_SHOWN: &str = "History Shown";
pub const AUTOMATIC: &str = "Automatic";
pub const MEDIA_FOUNDATION: &str = "Windows Media Foundation";
pub const FFMPEG: &str = "FFmpeg";

pub fn interface_held(chosen: u16, applied: u16, room: app_state::settings::Room) -> String {
    let [w, h] = app_state::settings::interface_needs(chosen);
    let (applied, chosen, full) = (widget_core::format::percent_text(applied), widget_core::format::percent_text(chosen), widget_core::format::percent_text(app_state::settings::UNSCALED));
    format!("Held at {applied}: the window is {} × {} at {full}, and {chosen} needs {w} × {h}. {chosen} stays chosen and applies when the window is that large.", room[0], room[1])
}

pub use app_base::ui_types::Folder;

pub const SECTIONS: &[(Section, &str)] = &[(Section::Folders, "Folders"), (Section::Appearance, "Appearance"), (Section::Map(MapPage::Graphics), "Map"), (Section::Widgets, "Widgets"), (Section::KeyBindings, "Key Bindings"), (Section::About, "About & Data")];
pub const MAP_PAGES: &[(MapPage, &str)] = &[(MapPage::Graphics, "Graphics"), (MapPage::Layers, "Layers"), (MapPage::Sound, "Sound"), (MapPage::VisualMods, "Visual Mods")];

pub fn same_section(a: Section, b: Section) -> bool {
    std::mem::discriminant(&a) == std::mem::discriminant(&b)
}

pub fn section_label(section: Section) -> &'static str {
    SECTIONS.iter().find(|(at, _)| same_section(*at, section)).map_or("", |(_, label)| *label)
}

pub fn page_label(section: Section) -> &'static str {
    match section {
        Section::Map(page) => map_page_label(page),
        _ => section_label(section),
    }
}

pub fn map_page_label(page: MapPage) -> &'static str {
    MAP_PAGES.iter().find(|(at, _)| *at == page).map_or("", |(_, label)| *label)
}

fn section_icon(section: Section) -> Icon {
    match section {
        Section::Folders => Icon::Folder,
        Section::Appearance => Icon::Palette,
        Section::Map(_) => Icon::Map,
        Section::Widgets => Icon::Grid,
        Section::KeyBindings => Icon::Keyboard,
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

const GRAPHICS: Section = Section::Map(MapPage::Graphics);
const LAYERS: Section = Section::Map(MapPage::Layers);
const SOUND: Section = Section::Map(MapPage::Sound);
const VISUAL_MODS: Section = Section::Map(MapPage::VisualMods);

const ENTRIES: &[SettingEntry] = &[
    SettingEntry { id: "folders.game", section: Section::Folders, title: "Game Folder", keywords: "install steam executable flags art hoi4" },
    SettingEntry { id: "folders.user", section: Section::Folders, title: "Paradox User Folder", keywords: "documents mods dlc user data" },
    SettingEntry { id: "folders.detect", section: Section::Folders, title: DETECT_FOLDERS, keywords: "auto locate scan steam" },
    SettingEntry { id: "folders.recordings", section: Section::Folders, title: "Recordings Folder", keywords: "library replays campaigns" },
    SettingEntry { id: "appearance.scheme", section: Section::Appearance, title: "Colour Scheme", keywords: "dark light system mode color" },
    SettingEntry { id: "appearance.themes", section: Section::Appearance, title: "Themes", keywords: "theme palette custom colours fonts corners glass backdrop opacity menus hovers popups dialogs transparency import export new" },
    SettingEntry { id: "appearance.motion", section: Section::Appearance, title: "Motion", keywords: "animation reduced transitions" },
    SettingEntry { id: "appearance.chart_motion", section: Section::Appearance, title: "Chart Motion", keywords: "snappy smooth cinematic animation" },
    SettingEntry { id: "appearance.smooth_numbers", section: Section::Appearance, title: SMOOTH_NUMBERS, keywords: "figures digits fade playback animation" },
    SettingEntry { id: "appearance.frame_rate", section: Section::Appearance, title: "Playback Frame Rate", keywords: "fps 30 60 120 uncapped refresh" },
    SettingEntry { id: "appearance.font_size", section: Section::Appearance, title: FONT_SIZE, keywords: "text typography size larger smaller" },
    SettingEntry { id: "appearance.interface_scale", section: Section::Appearance, title: INTERFACE_SCALE, keywords: "zoom ui size dpi larger bigger text" },
    SettingEntry { id: "appearance.word_wrap", section: Section::Appearance, title: WORD_WRAP, keywords: "tables text lines wrap" },
    SettingEntry { id: "map.game", section: GRAPHICS, title: MATCH_GAME, keywords: "revert defaults graphics game follow" },
    SettingEntry { id: "map.anti_aliasing", section: GRAPHICS, title: "Anti-Aliasing", keywords: "msaa samples smooth edges" },
    SettingEntry { id: "map.texture", section: GRAPHICS, title: "Texture Quality", keywords: "textures high medium low" },
    SettingEntry { id: "map.vsync", section: GRAPHICS, title: "Vertical Sync", keywords: "vsync tear frame rate display" },
    SettingEntry { id: "map.frame_limit", section: GRAPHICS, title: FRAME_LIMIT, keywords: "fps cap battery limit maps" },
    SettingEntry { id: "map.diagnostics", section: GRAPHICS, title: "Technical Overlay", keywords: "fps debug stats overlay diagnostics technical ctrl f3 problems" },
    SettingEntry { id: "map.map_scale", section: GRAPHICS, title: "Map Interface Scale", keywords: "map zoom ui size match game" },
    SettingEntry { id: "map.quality", section: GRAPHICS, title: "Quality", keywords: "resolution shaders reflections shadows day night cycle" },
    SettingEntry { id: "map.world", section: LAYERS, title: "World", keywords: "map layers water borders rivers trees railways buildings weather sky" },
    SettingEntry { id: "map.labels", section: LAYERS, title: "Labels And Tooltips", keywords: "map layers country city names floating text tooltips" },
    SettingEntry { id: "map.units", section: LAYERS, title: "Units", keywords: "map layers 3d units counters icons nato arrows" },
    SettingEntry { id: "map.air_missions", section: LAYERS, title: crate::map_rows::AIR_MISSIONS_TITLE, keywords: "map layers aircraft air missions flights patrol bombing" },
    SettingEntry { id: "map.plans", section: LAYERS, title: "Plans", keywords: "map layers battle plans front lines allied" },
    SettingEntry { id: "map.fog", section: LAYERS, title: "Fog Of War", keywords: "shroud visibility map view" },
    SettingEntry { id: "map.muted", section: SOUND, title: "Mute Map Audio", keywords: "sound volume quiet" },
    SettingEntry { id: "map.sound", section: SOUND, title: "Volumes", keywords: "sound volume music ambient voice audio" },
    SettingEntry { id: "map.visual_mods", section: VISUAL_MODS, title: MODS_FOR_ART, keywords: "mods artwork fonts interface visual" },
    SettingEntry { id: "widgets.footers", section: Section::Widgets, title: "Widget Footers", keywords: "display widgets totals counts units labels" },
    SettingEntry { id: "widgets.highlight", section: Section::Widgets, title: "Highlight Selected Country", keywords: "selected followed band tint emphasis widgets" },
    SettingEntry { id: "widgets.always_show", section: Section::Widgets, title: "Always Show", keywords: "selected country pinned row follow widgets" },
    SettingEntry { id: "widgets.top", section: Section::Widgets, title: "Countries Shown", keywords: "count top rows rankings widgets" },
    SettingEntry { id: "widgets.rank_changes", section: Section::Widgets, title: "Rank Changes", keywords: "triangles rankings race tables widgets" },
    SettingEntry { id: "widgets.row_height", section: Section::Widgets, title: "Row Height", keywords: "tables compact comfortable density widgets" },
    SettingEntry { id: "widgets.bars", section: Section::Widgets, title: "Bars Behind Figures", keywords: "tables columns sorted widgets" },
    SettingEntry { id: "widgets.legend", section: Section::Widgets, title: "Legend", keywords: "charts key top bottom side widgets" },
    SettingEntry { id: "widgets.end_labels", section: Section::Widgets, title: "End Labels", keywords: "charts lines names widgets" },
    SettingEntry { id: "widgets.bar_labels", section: Section::Widgets, title: "Labels On Bars And Rings", keywords: "charts bars rings parts values widgets" },
    SettingEntry { id: "widgets.area", section: Section::Widgets, title: "Area Fill", keywords: "charts lines shading widgets" },
    SettingEntry { id: "widgets.ratio", section: Section::Widgets, title: "Butterfly Ratio", keywords: "charts butterfly paired widgets" },
    SettingEntry { id: "widgets.time_axis", section: Section::Widgets, title: "Time Axis", keywords: "charts months fold true time unrecorded widgets" },
    SettingEntry { id: "widgets.art", section: Section::Widgets, title: "Game Artwork", keywords: "timelines logs icons pictures widgets" },
    SettingEntry { id: "widgets.ended", section: Section::Widgets, title: "Ended Items", keywords: "timelines former dissolved shown hidden widgets" },
    SettingEntry { id: "widgets.count_for", section: Section::Widgets, title: "Expeditionary Forces Count For", keywords: "owner host roster fleets count army air navy widgets" },
    SettingEntry { id: "widgets.country_names", section: Section::Widgets, title: "Country Names", keywords: "flags names countries labels widgets" },
    SettingEntry { id: "widgets.country_colours", section: Section::Widgets, title: crate::settings_widgets::COUNTRY_COLOURS, keywords: "colors countries lines charts bars campaign widgets" },
    SettingEntry { id: "widgets.expanded_align", section: Section::Widgets, title: crate::settings_widgets::EXPANDED_WIDGETS, keywords: "expand expanded full screen centre center left align alignment layout widgets" },
    SettingEntry { id: "widgets.recorded_colours", section: Section::Widgets, title: crate::settings_widgets::RECORDED_COLOURS, keywords: "country colors raw adjusted readable lightness game map widgets" },
    SettingEntry { id: "widgets.colour_saturation", section: Section::Widgets, title: crate::settings_widgets::COLOUR_SATURATION, keywords: "colors vivid vibrant intense muted contrast chroma charts bars lines heat slider widgets" },
    SettingEntry { id: "about.version", section: Section::About, title: "Version", keywords: "version release channel update stable nightly" },
    SettingEntry { id: "export.encoder", section: Section::About, title: ENCODER, keywords: "export video encoding media foundation ffmpeg mp4" },
    SettingEntry { id: "export.ffmpeg", section: Section::About, title: FFMPEG_PATH, keywords: "export video ffmpeg path executable browse" },
    SettingEntry { id: "about.pages", section: Section::About, title: BUILT_IN_PAGES, keywords: "reset analytics pages layouts defaults restore data" },
    SettingEntry { id: "about.hidden", section: Section::About, title: SHOW_HIDDEN, keywords: "hidden ideas events regions keys game content debug data" },
    SettingEntry { id: "about.designers", section: Section::About, title: DESIGNERS_UNLOCKED_ONLY, keywords: "designer equipment division template modules upgrades sub-units battalions technology research unlocked limit" },
    SettingEntry { id: "diagnostics.recording", section: Section::About, title: RECORDING, keywords: "campaign open branch diagnostics history" },
    SettingEntry { id: "diagnostics.report", section: Section::About, title: SUPPORT_REPORT, keywords: "copy log support cache diagnostics" },
];

pub fn matching_settings(query: &str) -> Vec<&'static SettingEntry> {
    let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if terms.is_empty() {
        return Vec::new();
    }
    ENTRIES
        .iter()
        .chain(crate::settings_keys::entries())
        .filter(|entry| {
            let haystack = format!("{} {} {} {}", entry.title, entry.keywords, section_label(entry.section), page_label(entry.section)).to_lowercase();
            terms.iter().all(|term| haystack.contains(term.as_str()))
        })
        .collect()
}

pub fn marked(title: &str, query: &str) -> Option<(usize, usize)> {
    let lower = title.to_lowercase();
    query.split_whitespace().map(str::to_lowercase).find_map(|term| lower.find(&term).map(|at| (at, at + term.len()))).filter(|(from, to)| title.is_char_boundary(*from) && title.is_char_boundary(*to))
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

pub fn modal_id() -> egui::Id {
    egui::Id::new("settings modal")
}

fn nav_row(m: &mut Menu<'_>, id: egui::Id, icon: Option<Icon>, current: bool, child: bool, add: impl FnOnce(&mut Menu<'_>)) -> egui::Response {
    let c = m.kit.c;
    let lead = c.nav_parent_icon_size + c.nav_item_gap;
    let (height, pad_left) = if child { (c.nav_child_height, c.nav_item_pad_left + lead - c.nav_child_indent) } else { (c.nav_parent_height, c.nav_item_pad_left) };
    let style = Style { min_size: taffy::Size { width: auto(), height: length(height) }, padding: taffy::Rect { left: length(pad_left), right: length(c.nav_item_pad_right), top: length(0.0), bottom: length(0.0) }, ..build::row(c.nav_item_gap) };
    m.nav_row(id, current, style, |m| {
        if let Some(icon) = icon {
            m.boxed(build::centred(build::fixed(c.nav_parent_icon_size, c.nav_parent_icon_size)), |m| m.icon(icon, c.nav_parent_icon_size, if current { c.row_ink } else { c.quiet_ink }, false));
        }
        m.boxed(build::grow(build::row(0.0)), add);
    })
}

fn nav_info(response: &egui::Response, label: &str, selected: bool) {
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label);
        info.selected = Some(selected);
        info
    });
}

fn nav(m: &mut Menu<'_>, app: &App, at: Section, height: f32, acts: &mut Vec<Act>) {
    let search_key = app.keymap().first(app_state::keys::Action::Search);
    let c = m.kit.c;
    let ctx = m.ctx();
    let mut query = ctx.data(|data| data.get_temp::<String>(search_query_key())).unwrap_or_default();
    let search = m.search(search_id(), &mut query, SEARCH_SETTINGS_LABEL, SEARCH_SETTINGS, search_key);
    let field = &search.field;
    let results = matching_settings(&query);
    let mut selected = if field.changed() || search.cleared { 0 } else { ctx.data(|data| data.get_temp::<usize>(search_index_key())).unwrap_or(0) };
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
        m.scroll(egui::Id::new("settings navigation"), height, |m| {
            m.boxed(build::column(c.side_nav_gap), |m| {
                for &(section, label) in SECTIONS {
                    let on_map = matches!(section, Section::Map(_)) && matches!(at, Section::Map(_));
                    let current = same_section(section, at) && !on_map;
                    let font = if same_section(section, at) { c.nav_parent_current_font } else { c.nav_parent_font };
                    let response = nav_row(m, egui::Id::new(("settings nav", label)), Some(section_icon(section)), current, false, |m| m.label(label, font, c.row_ink, false));
                    nav_info(&response, label, same_section(section, at));
                    if response.clicked() && !same_section(section, at) {
                        acts.push(Act::app(AppEvent::Go(Location::Settings(section))));
                    }
                    if matches!(section, Section::Map(_)) {
                        map_children(m, at, acts);
                    }
                }
            });
        });
    } else {
        if entered && let Some(&entry) = results.get(selected) {
            activate = Some(entry);
        }
        if results.is_empty() {
            m.boxed(Style { padding: build::pad(c.nav_row_pad_x, m.kit.space(SpaceRole::Xs)), ..build::column(0.0) }, |m| m.wrapped(NO_SETTINGS_MATCH, c.nav_detail_font, c.quiet_ink));
        } else {
            let list = egui::Id::new("settings search results");
            if field.changed() {
                build::set_offset(&ctx, list, 0.0);
            }
            m.scroll(list, height, |m| {
                for (index, &entry) in results.iter().enumerate() {
                    let id = egui::Id::new(("settings result", entry.id, page_label(entry.section)));
                    let response = nav_row(m, id, None, index == selected, false, |m| result_line(m, entry, &query));
                    if index == selected && field.has_focus() && (up || down) {
                        m.reveal_key(id);
                    }
                    nav_info(&response, &format!("{} · {}", entry.title, page_label(entry.section)), index == selected);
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

fn result_line(m: &mut Menu<'_>, entry: &SettingEntry, query: &str) {
    let c = m.kit.c;
    let title = entry.title;
    let pad = m.kit.space(SpaceRole::Xs);
    let lines = Style { flex_wrap: FlexWrap::Wrap, gap: taffy::Size { width: length(c.nav_row_gap), height: length(0.0) }, padding: build::pad(0.0, pad), ..build::grow(build::row(0.0)) };
    m.boxed(lines, |m| {
        m.boxed(Style { flex_wrap: FlexWrap::Wrap, flex_grow: 1.0, flex_shrink: 1.0, min_size: taffy::Size { width: length(0.0), height: auto() }, ..build::row(0.0) }, |m| match marked(title, query) {
            Some((from, to)) => {
                for (run, font) in [(&title[..from], c.nav_parent_font), (&title[from..to], c.nav_parent_current_font), (&title[to..], c.nav_parent_font)] {
                    for word in run.split_inclusive(' ') {
                        m.text(word, font, c.row_ink);
                    }
                }
            }
            None => {
                for word in title.split_inclusive(' ') {
                    m.text(word, c.nav_parent_font, c.row_ink);
                }
            }
        });
        m.wrapped(page_label(entry.section), c.nav_detail_font, c.quiet_ink);
    });
}

fn map_children(m: &mut Menu<'_>, at: Section, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let ctx = m.ctx();
    let open = matches!(at, Section::Map(_));
    let (changed, before) = since(&ctx, egui::Id::new("settings map children"), &open);
    let progress = if before.is_some() { eased(&ctx, &m.kit, m.kit.tokens.motion.settle, changed) } else { 1.0 };
    let shown = if open { progress } else { 1.0 - progress };
    if shown <= 0.0 {
        return;
    }
    let count = MAP_PAGES.len() as f32;
    let full = c.nav_children_pad_top + count * c.nav_child_height + (count - 1.0) * c.side_nav_gap + c.nav_children_pad_bottom;
    m.scroll(egui::Id::new("settings map children clip"), full * shown, |m| {
        let pages = Style { padding: taffy::Rect { left: length(c.nav_child_indent), right: length(0.0), top: length(c.nav_children_pad_top), bottom: length(c.nav_children_pad_bottom) }, ..build::column(c.side_nav_gap) };
        m.boxed(pages, |m| {
            for &(page, label) in MAP_PAGES {
                let current = at == Section::Map(page);
                let font = if current { c.nav_child_current_font } else { c.nav_child_font };
                let response = nav_row(m, egui::Id::new(("settings nav map", label)), None, current, true, |m| m.label(label, font, c.row_ink, false));
                nav_info(&response, label, current);
                if response.clicked() && !current {
                    acts.push(Act::app(AppEvent::Go(Location::Settings(Section::Map(page)))));
                }
            }
        });
    });
}

pub fn change(acts: &mut Vec<Act>, next: Settings) {
    acts.push(Act::app(AppEvent::Settings(next)));
}

pub use app_base::ui_types::DraftRefused;

pub struct Inputs<'a> {
    pub diagnostics: Option<&'a str>,
    pub map: &'a crate::map_gear::Inputs<'a>,
    pub encoders: Option<&'a Encoders>,
    pub version: &'a str,
}

pub fn closed(ctx: &egui::Context, kit: &Kit) {
    crate::menu::modal::fade_out(ctx, kit, modal_id());
}

pub fn hairline(m: &mut Menu<'_>, across: bool) {
    let hairline = m.kit.hairline();
    let size = if across { taffy::Size { width: auto(), height: length(hairline) } } else { taffy::Size { width: length(hairline), height: auto() } };
    m.add(Style { size, flex_shrink: 0.0, align_self: Some(AlignSelf::STRETCH), ..Default::default() }, Mark::Rule);
}

pub fn nav_width(c: &scene_style::ChromeStyle, window: f32) -> f32 {
    if window < c.settings_nav_compact_below { c.settings_nav_compact_width } else { c.settings_nav_width }
}

pub fn compact(c: &scene_style::ChromeStyle, window: f32) -> bool {
    window < c.settings_nav_compact_below
}

pub fn modal(ctx: &egui::Context, kit: &Kit, app: &App, at: Section, inputs: &Inputs<'_>, drafts: &mut BTreeMap<Folder, String>, acts: &mut Vec<Act>) {
    let c = kit.c;
    let screen = ctx.content_rect();
    let fill = screen.width() < c.settings_modal_fill_below;
    let margin = c.settings_modal_margin;
    let size = if fill { screen.size() } else { egui::vec2((screen.width() - margin - margin).min(c.settings_modal_max_width), (screen.height() - margin - margin).min(c.settings_modal_max_height)) };
    let mut close = false;
    let shape = crate::menu::Modal { id: modal_id(), label: SETTINGS, width: size.x, height: Some(size.y), radius: (!fill).then_some(c.overlay_radius) };
    let window = screen.width();
    let out = crate::menu::modal(ctx, kit, &shape, |m| {
        let whole = Style { size: taffy::Size { width: auto(), height: length(size.y) }, align_items: AlignItems::STRETCH, ..build::row(0.0) };
        let radius = shape.radius.map_or(0.0, |role| kit.tokens.radius.get(role));
        m.boxed(whole, |m| {
            let gap = c.side_nav_gap;
            let nav_width = nav_width(&c, window);
            let side = Style { size: taffy::Size { width: length(nav_width), height: auto() }, flex_shrink: 0.0, padding: build::pad(c.settings_nav_pad, c.settings_nav_pad), ..build::column(gap) };
            let results = (size.y - c.settings_nav_pad - c.settings_nav_pad - c.catalogue_search_height - c.sidebar_pad).max(0.0);
            let sidebar = m.add(side, Mark::Fill { role: c.settings_body_band, radius, opacity: c.settings_body_opacity });
            m.inside(sidebar, |m| nav(m, app, at, results, acts));
            hairline(m, false);
            m.boxed(build::grow(build::column(0.0)), |m| {
                let head = Style { size: taffy::Size { width: auto(), height: length(c.settings_modal_header_height) }, flex_shrink: 0.0, padding: build::pad(c.settings_modal_header_pad_x, 0.0), ..build::row(m.kit.space(SpaceRole::Xs)) };
                m.boxed(head, |m| {
                    m.text(SETTINGS, TypeRole::Body, c.quiet_ink);
                    m.icon(Icon::ChevronRight, c.nav_chevron_size, c.quiet_ink, false);
                    match at {
                        Section::Map(page) => {
                            m.text(section_label(at), TypeRole::Body, c.quiet_ink);
                            m.icon(Icon::ChevronRight, c.nav_chevron_size, c.quiet_ink, false);
                            m.label(map_page_label(page), TypeRole::BodyStrong, c.overlay_ink, false);
                        }
                        _ => m.label(section_label(at), TypeRole::BodyStrong, c.overlay_ink, false),
                    }
                    close = m.icon_button(egui::Id::new("settings close"), Icon::Close, CLOSE_SETTINGS, false, Availability::Open).clicked();
                });
                hairline(m, true);
                let body = (size.y - c.settings_modal_header_height - c.control_stroke).max(0.0);
                let width = size.x - nav_width - c.control_stroke;
                m.boxed(Style { size: taffy::Size { width: auto(), height: length(body) }, ..build::column(0.0) }, |m| {
                    let ctx = m.ctx();
                    let page_key = egui::Id::new("settings page shown");
                    let previous = ctx.data(|data| data.get_temp::<Section>(page_key));
                    if previous.is_some_and(|was| was != at) {
                        crate::menu::build::set_offset(&ctx, egui::Id::new(("settings page", at)), 0.0);
                    }
                    if previous != Some(at) {
                        ctx.data_mut(|data| data.insert_temp(page_key, at));
                    }
                    m.scroll(egui::Id::new(("settings page", at)), body, |m| page(m, app, at, inputs, drafts, (width, window), acts));
                });
            });
        });
    });
    if close || out.dismissed {
        if close {
            closed(ctx, kit);
        } else {
            crate::menu::host::ghost(ctx, &kit.floating(), modal_id());
        }
        acts.push(Act::app(AppEvent::Go(app.back())));
    }
}

pub fn section(m: &mut Menu<'_>, title: &str, count: Option<&str>, actions: impl FnOnce(&mut Menu<'_>), add: impl FnOnce(&mut Menu<'_>)) {
    heading(m, title, count, actions);
    group(m, add);
    m.space(m.kit.c.settings_block_gap);
}

pub fn heading(m: &mut Menu<'_>, title: &str, count: Option<&str>, actions: impl FnOnce(&mut Menu<'_>)) {
    let c = m.kit.c;
    let head = Style { size: taffy::Size { width: auto(), height: length(c.settings_section_head_height) }, padding: build::pad(c.settings_row_pad_x, 0.0), ..build::row(c.button_gap) };
    m.boxed(head, |m| {
        m.label(title, c.heading_font, c.overlay_ink, false);
        if let Some(count) = count {
            m.text(count, TypeRole::Label, c.quiet_ink);
        }
        actions(m);
    });
    m.space(m.kit.space(SpaceRole::Sm));
}

pub fn group<R>(m: &mut Menu<'_>, add: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    let c = m.kit.c;
    let radius = m.kit.tokens.radius.get(c.overlay_radius);
    let light = m.kit.tokens.mode == Mode::Light;
    let (opacity, line) = if light { (c.settings_group_light_opacity, c.divider_line) } else { (c.settings_group_dark_opacity, c.overlay_edge) };
    let at = m.add(build::column(0.0), Mark::Plate { fill: Some((c.settings_group_band, opacity)), line: Some((line, 1.0)), width: c.control_stroke, radius });
    m.inside(at, add)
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

pub fn settings_row(m: &mut Menu<'_>, target_id: &str, first: bool, height: Height, add: impl FnOnce(&mut Menu<'_>)) {
    settings_row_in(m, target_id, first, height, None, add);
}

pub fn settings_row_in(m: &mut Menu<'_>, target_id: &str, first: bool, height: Height, ground: Option<(scene_style::ColourRole, f32)>, add: impl FnOnce(&mut Menu<'_>)) {
    let c = m.kit.c;
    if !first {
        hairline(m, true);
    }
    let shown = flash(m, target_id);
    let key = m.auto_id();
    let style = m.row_style(height);
    let kind = match (shown, ground) {
        (Some((strength, _)), _) => Mark::Fill { role: c.placeholder_band, radius: 0.0, opacity: strength },
        (None, Some((role, opacity))) => Mark::Fill { role, radius: 0.0, opacity },
        (None, None) => Mark::Box,
    };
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

pub fn row(m: &mut Menu<'_>, target_id: &str, first: bool, title: &str, control: impl FnOnce(&mut Menu<'_>)) {
    lined(m, target_id, first, Height::Row, title, control);
}

pub fn lined(m: &mut Menu<'_>, target_id: &str, first: bool, height: Height, title: &str, control: impl FnOnce(&mut Menu<'_>)) {
    settings_row(m, target_id, first, height, |m| m.labelled(title, control));
}

fn status(m: &mut Menu<'_>, text: &str) {
    let ink = m.kit.c.quiet_ink;
    m.text(text, TypeRole::Body, ink);
}

fn path_field(m: &mut Menu<'_>, id: egui::Id, draft: &mut String, name: &str, placeholder: &str) -> egui::Response {
    let width = m.kit.c.settings_path_width;
    m.boxed(Style { size: taffy::Size { width: length(width), height: auto() }, flex_shrink: 1.0, min_size: taffy::Size { width: length(0.0), height: auto() }, ..build::row(0.0) }, |m| m.field(id, draft, name, placeholder, None))
}

pub fn held_tip(m: &mut Menu<'_>, response: egui::Response, tip: &str) -> egui::Response {
    let kit = m.kit.clone();
    kit_ui::on_hover_tooltip(response, &kit, tip, false)
}

fn page_pad(c: &scene_style::ChromeStyle, width: f32) -> f32 {
    if width <= c.settings_narrow_below { c.settings_narrow_pad_x } else { c.page_pad_x }
}

pub fn row_room(c: &scene_style::ChromeStyle, width: f32) -> f32 {
    let pad_x = page_pad(c, width);
    (width - pad_x - pad_x).min(c.settings_max_width) - c.settings_row_pad_x - c.settings_row_pad_x - c.control_stroke - c.control_stroke
}

fn page(m: &mut Menu<'_>, app: &App, at: Section, inputs: &Inputs<'_>, drafts: &mut BTreeMap<Folder, String>, (width, window): (f32, f32), acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let settings = app.settings().value();
    let pad_x = page_pad(&c, width);
    let outer = Style { padding: taffy::Rect { left: length(pad_x), right: length(pad_x), top: length(pad_x), bottom: length(c.settings_pad_bottom) }, align_items: AlignItems::CENTER, ..build::column(0.0) };
    m.boxed(outer, |m| {
        let inner = Style { size: taffy::Size { width: percent(1.0), height: auto() }, max_size: taffy::Size { width: length(c.settings_max_width), height: auto() }, ..build::column(0.0) };
        m.boxed(inner, |m| {
            for save in crate::chrome::failed_saves(app) {
                save.row(m, acts);
                m.space(c.settings_row_pad_x);
            }
            let compact = compact(&c, window);
            match at {
                Section::Folders => folders(m, app, drafts, acts),
                Section::Appearance => appearance(m, app, settings, (row_room(&c, width), compact), acts),
                Section::Map(page) => crate::settings_map::page(m, app, settings, inputs.map, page, compact, acts),
                Section::Widgets => crate::settings_widgets::page(m, app, settings, inputs.map.countries, row_room(&c, width), acts),
                Section::KeyBindings => crate::settings_keys::page(m, app, settings, acts),
                Section::About => about(m, app, settings, inputs, acts),
            }
        });
    });
}

pub const IN_USE_THIS_SESSION: &str = "In Use This Session";
pub const THEME_NOT_IMPORTED: &str = "Theme Not Imported";
pub const THEME_NOT_EXPORTED: &str = "Theme Not Exported";
pub const IMAGE_NOT_ADDED: &str = "Image Not Added";

pub(crate) fn folder_setup(ctx: &egui::Context, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    let settings = app.settings().value();
    if !settings.review_folders || app.prompt().is_some() {
        return;
    }
    let id = egui::Id::new("first launch folders");
    let c = kit.c;
    let width = c.modal_pad_x + c.settings_path_width + c.modal_pad_x;
    let size = crate::menu::modal::fitted(ctx, kit, egui::vec2(width, ctx.content_rect().height()));
    let shape = crate::menu::Modal { id, label: "Set up folders", width: size.x, height: None, radius: Some(c.overlay_radius) };
    let folders = app.folders();
    let checking = app.folders_asked().is_some();
    let out = crate::menu::modal(ctx, kit, &shape, |m| {
        let body = Style { padding: build::pad(c.modal_pad_x, c.modal_pad_y), ..build::column(c.settings_row_pad_x) };
        m.boxed(body, |m| {
            m.heading_text(shape.label);
            let header = c.modal_pad_y + c.settings_modal_header_height + c.settings_row_pad_x;
            let footer = c.settings_row_pad_x + c.button_height + c.modal_pad_y;
            m.scroll(id.with("locations"), (size.y - header - footer).max(kit.row().height), |m| {
                group(m, |m| {
                    for (folder, path, choose) in [
                        (Folder::Game, folders.game, "Find Game…"),
                        (Folder::User, folders.user, "Browse…"),
                        (Folder::Recordings, folders.recordings, "Choose folder…"),
                    ] {
                        let failed = folder == Folder::Recordings && matches!(app.library().state(), app_state::library::Listing::Failed { .. });
                        let action = if path.is_some() && !failed { "Change…" } else { choose };
                        settings_row(m, folder.search_id(), folder == Folder::Game, Height::Row, |m| {
                            m.row(c.settings_row_pad_x, |m| {
                                m.boxed(build::grow(build::column(c.menu_item_gap)), |m| {
                                    m.wrapped(folder.label(), TypeRole::BodyStrong, c.overlay_ink);
                                    match path {
                                        Some(path) => {
                                            let ink = if failed { c.error_ink } else { c.overlay_quiet_ink };
                                            m.multiline(&path.display().to_string(), TypeRole::Label, ink, crate::menu::Lines::Path);
                                        }
                                        None => m.wrapped("Not found", TypeRole::Label, c.warning_ink),
                                    }
                                });
                                if m.button_as(id.with(folder), Kind::Secondary, Size::Small, None, action, !checking).clicked() {
                                    acts.push(Act::PickFolder(folder));
                                }
                            });
                        });
                    }
                });
                if let Some(notice) = app.notices().about(&app_state::notice::About::Fact(app_state::app::FOLDER_REFUSED.into())) {
                    m.space(c.popover_gap);
                    m.wrapped(&notice.text, TypeRole::Label, c.error_ink);
                }
            });
            m.buttons(|m| m.button_as(id.with("continue"), Kind::Primary, Size::Regular, None, "Continue", !checking).clicked())
        })
    });
    if out.inner || out.dismissed {
        let mut next = settings.clone();
        next.review_folders = false;
        change(acts, next);
    }
}

fn folder_row(m: &mut Menu<'_>, app: &App, folder: Folder, first: bool, drafts: &mut BTreeMap<Folder, String>, acts: &mut Vec<Act>) {
    let settings = app.settings().value();
    let session = app.session();
    let given = match folder {
        Folder::Game => session.game.as_ref(),
        Folder::User => session.user.as_ref(),
        Folder::Recordings => session.recordings.as_ref(),
    };
    lined(m, folder.search_id(), first, Height::Row, folder.label(), |m| {
        let saved = folder.get(settings).map(|path| path.display().to_string()).unwrap_or_default();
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
        if !focused && !saved.is_empty() {
            held_tip(m, response, &saved);
        }
        let choose = m.button_as(id.with("choose"), Kind::Secondary, Size::Small, None, CHOOSE, true);
        if kit_ui::on_hover_tooltip(choose, &m.kit, &format!("Choose the {}", folder.label().to_lowercase()), false).clicked() {
            acts.push(Act::PickFolder(folder));
        }
    });
    if let Some(path) = given {
        let shown = path.display().to_string();
        lined(m, folder.search_id(), false, Height::Row, IN_USE_THIS_SESSION, |m| {
            let (c, field) = (m.kit.c, m.kit.field());
            let style = Style { size: taffy::Size { width: length(c.settings_path_width), height: length(field.height) }, flex_shrink: 1.0, min_size: taffy::Size { width: length(0.0), height: auto() }, padding: build::pad(field.pad_x, 0.0), align_items: AlignItems::CENTER, ..build::row(0.0) };
            let id = egui::Id::new(("folder in use", folder));
            let held = m.field_face(id, false, style, |m| m.label(&shown, c.field_font, c.overlay_ink, false));
            held.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, format!("{IN_USE_THIS_SESSION}: {shown}")));
            held_tip(m, held, &shown);
        });
    }
}

fn folders(m: &mut Menu<'_>, app: &App, drafts: &mut BTreeMap<Folder, String>, acts: &mut Vec<Act>) {
    let resolved = app.folders();
    let missing = resolved.game.is_none() || resolved.user.is_none();
    let mut detect = false;
    section(
        m,
        "Game",
        None,
        |m| {
            m.filler();
            let kind = if missing { Kind::Primary } else { Kind::Quiet };
            detect = m.button_as(egui::Id::new("detect folders"), kind, Size::Small, Some(Icon::Search), DETECT_FOLDERS, true).clicked();
        },
        |m| {
            folder_row(m, app, Folder::Game, true, drafts, acts);
            folder_row(m, app, Folder::User, false, drafts, acts);
        },
    );
    if detect {
        acts.push(Act::DetectFolders);
    }
    section(m, "Recordings", None, |_| {}, |m| folder_row(m, app, Folder::Recordings, true, drafts, acts));
}

pub fn choice<T: PartialEq + Copy>(m: &mut Menu<'_>, id: egui::Id, name: &str, current: T, options: &[(T, &str)], mut set: impl FnMut(T)) {
    let labels: Vec<&str> = options.iter().map(|(_, name)| *name).collect();
    let selected = options.iter().position(|(value, _)| *value == current);
    if let Some(at) = m.segments(id, &Segments::new(name, &labels, selected))
        && let Some((value, _)) = options.get(at)
        && *value != current
    {
        set(*value);
    }
}

pub fn select<T: PartialEq + Clone>(m: &mut Menu<'_>, id: egui::Id, label: &str, current: &T, options: &[(T, String)]) -> Option<T> {
    let width = m.kit.c.settings_select_width;
    m.select(id, label, current, options, width)
}

pub fn percent_readout(value: f64) -> String {
    widget_core::format::percent_text(value.round())
}

pub fn percent_steps(range: &std::ops::RangeInclusive<f32>) -> Steps<'static> {
    Steps { low: f64::from(*range.start()), high: f64::from(*range.end()), step: 1.0, text: &percent_readout }
}

pub fn slider(m: &mut Menu<'_>, id: egui::Id, label: &str, value: u16, range: std::ops::RangeInclusive<f32>) -> Option<u16> {
    let mut shown = f64::from(value);
    let response = m.range(id, &mut shown, &percent_steps(&range), label, Availability::Open);
    (response.changed() && shown.round() as u16 != value).then_some(shown.round() as u16)
}

pub fn switch(m: &mut Menu<'_>, id: &str, value: bool, label: &str) -> Option<bool> {
    m.switch(egui::Id::new(("settings switch", id)), value, label, Availability::Open).to
}

pub fn confirm_from(m: &mut Menu<'_>, id: egui::Id, opener: &egui::Response, open: bool, title: &str, action: &str) -> bool {
    let ctx = m.ctx();
    if open {
        kit_ui::popover_toggle(&ctx, id, Some(opener.id));
    }
    if !kit_ui::popover_is_open(&ctx, id) {
        return false;
    }
    let mut confirmed = false;
    let pad = m.kit.space(scene_style::SpaceRole::Md);
    let config = kit_ui::PopoverConfig::new(id, kit_ui::AnchorRect::of(opener.rect), title).align(kit_ui::PopoverAlign::End).padding(egui::Vec2::splat(pad)).opener(kit_ui::popover_opener(&ctx, id));
    let out = crate::menu::popover(&ctx, &m.kit, config, |m| {
        let just = m.scope.just_opened;
        match m.confirm(Confirmation { title, action }, just) {
            ConfirmChoice::Confirm => {
                confirmed = true;
                m.scope.close();
            }
            ConfirmChoice::Cancel => m.scope.close(),
            ConfirmChoice::Pending => {}
        }
    });
    if out.closed {
        kit_ui::popover_close(&ctx, id, true);
    }
    confirmed
}

fn appearance(m: &mut Menu<'_>, app: &App, settings: &Settings, (room, compact): (f32, bool), acts: &mut Vec<Act>) {
    let look = &settings.appearance;
    let with = |edit: &dyn Fn(&mut Settings)| {
        let mut next = settings.clone();
        edit(&mut next);
        next
    };
    let mut out = Vec::new();
    section(m, "Colour Scheme", None, |_| {}, |m| {
        settings_row(m, "appearance.scheme", true, Height::Row, |m| crate::theme_library::scheme_tiles(m, settings, &mut out));
    });
    let mut asked = Vec::new();
    section(
        m,
        "Themes",
        None,
        |m| {
            m.filler();
            let import = m.button_as(egui::Id::new("import theme"), Kind::Quiet, Size::Small, None, IMPORT_THEME, true);
            crate::theme_library::import(m, &import, app, &mut asked);
            if m.button_as(egui::Id::new("new theme"), Kind::Secondary, Size::Small, Some(Icon::Plus), NEW_THEME, true).clicked() {
                let mut draft = app_state::look::built_in_theme(app_state::look::reference());
                draft.id = settings.free_theme_id();
                draft.name = settings.free_theme_name(NEW_THEME);
                asked.push(Act::app(AppEvent::Theme(ThemeEvent::Begin { base: None, draft, half: editing_half(&m.kit) })));
            }
        },
        |m| {
            settings_row(m, "appearance.themes", true, Height::Row, |m| crate::theme_library::library(m, settings, (room, compact), &mut out, acts));
            files_status(m, app, acts);
        },
    );
    acts.extend(asked);
    section(m, "Motion", None, |_| {}, |m| {
        row(m, "appearance.motion", true, "Motion", |m| choice(m, egui::Id::new("settings motion"), "Motion", look.motion, &[(Motion::System, "System"), (Motion::Full, "Full"), (Motion::Reduced, "Reduced")], |motion| out.push(with(&|s| s.appearance.motion = motion))));
        row(m, "appearance.chart_motion", false, "Chart Motion", |m| {
            choice(m, egui::Id::new("settings chart motion"), "Chart Motion", look.chart_motion, &[(ChartMotion::Snappy, "Snappy"), (ChartMotion::Smooth, "Smooth"), (ChartMotion::Cinematic, "Cinematic")], |motion| out.push(with(&|s| s.appearance.chart_motion = motion)));
        });
        row(m, "appearance.smooth_numbers", false, SMOOTH_NUMBERS, |m| {
            if let Some(enabled) = switch(m, "smooth numbers", look.smooth_numbers, SMOOTH_NUMBERS) {
                out.push(with(&|s| s.appearance.smooth_numbers = enabled));
            }
        });
        row(m, "appearance.frame_rate", false, "Playback Frame Rate", |m| {
            choice(m, egui::Id::new("settings frame rate"), "Playback Frame Rate", look.frame_rate, &[(FrameRate::Thirty, "30"), (FrameRate::Sixty, "60"), (FrameRate::HundredTwenty, "120"), (FrameRate::Uncapped, UNCAPPED)], |rate| out.push(with(&|s| s.appearance.frame_rate = rate)));
        });
    });
    section(m, "Text", None, |_| {}, |m| {
        settings_row(m, "appearance.font_size", true, Height::Row, |m| {
            m.labelled_noted(FONT_SIZE, LARGER_TEXT, |m| {
                let range = app_state::settings::TEXT_SIZE;
                let sizes: Vec<(u8, String)> = ((range.start().round() as u8)..=(range.end().round() as u8)).map(|size| (size, format!("{size} px"))).collect();
                if let Some(size) = select(m, egui::Id::new("settings font size"), FONT_SIZE, &settings.typography.size, &sizes) {
                    out.push(with(&|s| s.typography.size = size));
                }
            });
        });
        settings_row(m, "appearance.interface_scale", false, Height::Row, |m| {
            let (chosen, applied, room) = (settings.map.interface_scale, app.interface_scale(), app.room());
            let note = if applied < chosen { format!("{} {INTERFACE_NOTE}", interface_held(chosen, applied, room)) } else { INTERFACE_NOTE.to_owned() };
            m.labelled_noted(INTERFACE_SCALE, &note, |m| {
                let steps = app_state::settings::INTERFACE_SCALES;
                let options: Vec<(u16, String)> = steps.iter().map(|step| (*step, widget_core::format::percent_text(step))).collect();
                let held: Vec<(usize, &str)> = steps.iter().enumerate().filter(|(_, step)| !app_state::settings::interface_fits(**step, room)).map(|(at, _)| (at, NEEDS_LARGER_WINDOW)).collect();
                let shown = widget_core::format::percent_text(chosen);
                let width = m.kit.c.settings_select_width;
                if let Some(step) = m.select_marked(egui::Id::new("settings interface scale"), INTERFACE_SCALE, &chosen, &options, width, &crate::menu::build::Marks { held: &held, shown: Some(&shown), ..Default::default() }) {
                    out.push(with(&|s| s.map.interface_scale = step));
                }
            });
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
        Files::Busy { .. } => settings_row(m, "appearance.file_status", false, Height::Row, |m| {
            let gap = m.kit.c.button_gap;
            m.row(gap, |m| {
                status(m, WORKING);
                if m.button_as(egui::Id::new("cancel file"), Kind::Quiet, Size::Small, None, CANCEL_FILE, true).clicked() {
                    acts.push(Act::app(AppEvent::Files(app_state::files::FilesEvent::Cancel)));
                }
            });
        }),
        Files::Failed { job, why } => settings_row(m, "appearance.file_status", false, Height::Row, |m| {
            let title = match job {
                app_state::files::Job::ImportTheme { .. } => THEME_NOT_IMPORTED,
                app_state::files::Job::ExportTheme { .. } => THEME_NOT_EXPORTED,
                app_state::files::Job::StoreImage { .. } => IMAGE_NOT_ADDED,
            };
            let shown = chrome_controls::status::failure(title, crate::chrome::TRY_AGAIN, why);
            let press = m.status(egui::Id::new("file job failed"), &shown);
            acts.extend(kit_ui::status_act(press, &shown, || Some(Act::app(AppEvent::Files(app_state::files::FilesEvent::Retry)))));
            if m.button_as(egui::Id::new("file job dismiss"), Kind::Quiet, Size::Small, None, crate::chrome::DISMISS, true).clicked() {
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

pub fn frame_limit(text: &str) -> Option<Option<u16>> {
    let text = text.trim();
    if text.is_empty() {
        return Some(None);
    }
    let range = app_state::settings::FRAME_LIMIT;
    let limit: f64 = text.parse().ok().filter(|limit: &f64| limit.is_finite())?;
    Some(Some(limit.round().clamp(f64::from(*range.start()), f64::from(*range.end())) as u16))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Encoder {
    Auto,
    MediaFoundation,
    Ffmpeg,
}

pub fn encoder_unfound(encoders: Option<&Encoders>, name: &str) -> Option<String> {
    let found = encoders?;
    match name {
        MEDIA_FOUNDATION => found.media_foundation.clone(),
        FFMPEG => found.ffmpeg.clone(),
        _ => None,
    }
}

fn about(m: &mut Menu<'_>, app: &App, settings: &Settings, inputs: &Inputs<'_>, acts: &mut Vec<Act>) {
    use app_state::settings::{Channel, ExportBackend};
    let mut out = Vec::new();
    section(m, "Version And Channel", None, |_| {}, |m| {
        row(m, "about.version", true, "Version", |m| {
            status(m, inputs.version);
            let id = egui::Id::new("settings update");
            if let Some((label, event)) = crate::update_entry::about(app.update().state()) {
                if m.button_as(id, Kind::Secondary, Size::Small, None, &label, event.is_some()).clicked()
                    && let Some(event) = event
                {
                    acts.push(Act::app(event));
                }
            } else if m.button_as(id, Kind::Secondary, Size::Small, None, "Downloads", true).clicked() {
                m.ctx().open_url(egui::OpenUrl::new_tab("https://github.com/Simcity400/BattlePlan/releases"));
            }
        });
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
    section(m, EXPORT_ENCODING, None, |_| {}, |m| {
        row(m, "export.encoder", true, ENCODER, |m| {
            let names = [(Encoder::Auto, AUTOMATIC), (Encoder::MediaFoundation, MEDIA_FOUNDATION), (Encoder::Ffmpeg, FFMPEG)];
            let options: Vec<(Encoder, String)> = names.iter().map(|(value, name)| (*value, (*name).to_owned())).collect();
            let warned: Vec<(usize, String)> = names.iter().enumerate().filter_map(|(at, (_, name))| encoder_unfound(inputs.encoders, name).map(|why| (at, why))).collect();
            let warn: Vec<(usize, &str)> = warned.iter().map(|(at, why)| (*at, why.as_str())).collect();
            let width = m.kit.c.settings_select_width;
            if let Some(picked) = m.select_marked(egui::Id::new("settings encoder"), ENCODER, &chosen, &options, width, &crate::menu::build::Marks { warn: &warn, ..Default::default() }) {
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
    });
    section(m, DATA, None, |_| {}, |m| {
        row(m, "about.hidden", true, SHOW_HIDDEN, |m| {
            if let Some(shown) = switch(m, "show hidden game content", settings.show_hidden, SHOW_HIDDEN) {
                let mut next = settings.clone();
                next.show_hidden = shown;
                out.push(next);
            }
        });
        row(m, "about.designers", true, DESIGNERS_UNLOCKED_ONLY, |m| {
            if let Some(limited) = switch(m, "limit designers to unlocks", settings.windows.designers_unlocked_only, DESIGNERS_UNLOCKED_ONLY) {
                let mut next = settings.clone();
                next.windows.designers_unlocked_only = limited;
                out.push(next);
            }
        });
        reset_pages(m, app, acts);
    });
    section(m, DIAGNOSTICS, None, |_| {}, |m| {
        match app.campaigns().shown() {
            Some((recording, branch)) => crate::recording_diagnostics::rows(m, recording, branch.id),
            None => row(m, "diagnostics.recording", true, RECORDING, |m| status(m, NO_CAMPAIGN_OPEN)),
        }
        report_rows(m, settings, inputs.diagnostics, acts);
    });
    for next in out {
        change(acts, next);
    }
}

fn report_shown_key() -> egui::Id {
    egui::Id::new("settings report shown")
}

fn report_rows(m: &mut Menu<'_>, settings: &Settings, text: Option<&str>, acts: &mut Vec<Act>) {
    let ctx = m.ctx();
    let shown = ctx.data(|data| data.get_temp::<bool>(report_shown_key())).unwrap_or(false);
    let mut toggled = false;
    row(m, "diagnostics.report", false, SUPPORT_REPORT, |m| {
        toggled = m.button_as(egui::Id::new("show report"), Kind::Quiet, Size::Small, None, if shown { HIDE_REPORT } else { SHOW_REPORT }, true).clicked();
        if m.button_as(egui::Id::new("copy report"), Kind::Secondary, Size::Small, Some(Icon::Copy), COPY_REPORT, true).clicked() {
            acts.push(Act::CopyDiagnostics);
        }
    });
    if toggled {
        ctx.data_mut(|data| data.insert_temp(report_shown_key(), !shown));
    }
    if let (true, Some(text)) = (shown, text) {
        let wrap = settings.typography.word_wrap;
        settings_row(m, "diagnostics.report_text", false, Height::Row, |m| report(m, egui::Id::new("diagnostics report"), wrap, text));
    }
}

pub fn report(m: &mut Menu<'_>, id: egui::Id, wrap: bool, text: &str) {
    let c = m.kit.c;
    let radius = m.kit.tokens.radius.get(c.control_radius);
    let pad = m.kit.space(SpaceRole::Sm);
    let at = m.add(Style { padding: build::pad(pad, pad), ..build::column(0.0) }, Mark::Fill { role: c.button_band, radius, opacity: 1.0 });
    m.inside(at, |m| {
        let body = |m: &mut Menu<'_>| m.mono(text, c.overlay_ink, wrap);
        if wrap {
            m.scroll(id, c.settings_report_max_height, body);
        } else {
            m.scroll_across(id, c.settings_report_max_height, body);
        }
        let held = m.prev_scroll(id);
        let width = m.prev_rect(id).map_or(0.0, |rect| rect.width());
        if let Some((_, _, view)) = held.filter(|(offset, content, view)| offset + view < content - 1.0) {
            let fade = c.settings_report_fade_height;
            m.add(Style { position: Position::Absolute, inset: taffy::Rect { left: length(pad), right: auto(), top: length(pad + view - fade), bottom: auto() }, size: taffy::Size { width: length(width), height: length(fade) }, ..Default::default() }, Mark::Fade { role: c.button_band, radius: 0.0 });
        }
    });
}

fn reset_pages(m: &mut Menu<'_>, app: &App, acts: &mut Vec<Act>) {
    let id = egui::Id::new("settings reset pages");
    let mut confirmed = false;
    row(m, "about.pages", false, BUILT_IN_PAGES, |m| {
        if app.pages().at_defaults() {
            return status(m, "Default");
        }
        let ask = m.button_as(id.with("ask"), Kind::Secondary, Size::Small, None, RESET_PAGES, true);
        confirmed = confirm_from(m, id.with("confirm"), &ask, ask.clicked(), RESET_PAGES_TITLE, RESET_PAGES);
    });
    if confirmed {
        acts.push(Act::app(AppEvent::Pages(app_state::pages::PagesEvent::ResetPages)));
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
        let ink = m.kit.c.quiet_ink;
        m.wrapped(&prompt.detail, TypeRole::Label, ink);
        m.buttons(|m| {
            if m.button_as(id.with("keep"), Kind::Secondary, Size::Regular, None, prompt.keep, true).clicked() {
                acts.push(leave(LeavingEvent::Stay));
            }
            if asking && m.button_as(id.with("discard"), if prompt.loses { Kind::Danger } else { Kind::Primary }, Size::Regular, None, prompt.discard, true).clicked() {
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

    fn kit(mode: scene_style::Mode) -> Kit {
        use scene_style::{FamilyStyles, Scale, Theme, Tokens};
        let scale = Scale::new(1.0).expect("a unit scale");
        Kit::new(&Tokens::resolve(Theme::built_in(mode), scale), &FamilyStyles::at(scale), true)
    }

    #[test]
    fn settings_sections_are_the_five_pages_and_map_holds_four_more() {
        let sections: Vec<Section> = SECTIONS.iter().map(|(section, _)| *section).collect();
        assert_eq!(sections, vec![Section::Folders, Section::Appearance, Section::Map(MapPage::Graphics), Section::Widgets, Section::KeyBindings, Section::About]);
        assert_eq!(section_label(Section::Widgets), "Widgets");
        assert_eq!(section_label(Section::About), "About & Data");
        assert_eq!((section_label(Section::Map(MapPage::Layers)), page_label(Section::Map(MapPage::Layers))), ("Map", "Layers"));
        assert_eq!(MAP_PAGES.iter().map(|(_, label)| *label).collect::<Vec<_>>(), ["Graphics", "Layers", "Sound", "Visual Mods"]);
    }

    #[test]
    fn the_theme_grid_drops_columns_before_it_squeezes_names() {
        let kit = kit(scene_style::Mode::Light);
        let c = &kit.c;
        let shown = |window: f32| {
            let fill = window < c.settings_modal_fill_below;
            let modal = if fill { window } else { (window - c.settings_modal_margin - c.settings_modal_margin).min(c.settings_modal_max_width) };
            crate::theme_library::columns(&kit, row_room(c, modal - nav_width(c, window) - c.control_stroke), compact(c, window))
        };
        assert_eq!(shown(1600.0), 3, "a full-width Settings fits three T3-width cards a row");
        assert_eq!(shown(999.0), 2, "below a 1,000 px window two cards a row");
        assert_eq!(shown(680.0), 1, "a full-window Settings at 680 px gives each card the whole row");
        assert_eq!(shown(360.0), 1);
        assert_eq!((nav_width(c, 1600.0), nav_width(c, 999.0)), (c.settings_nav_width, c.settings_nav_compact_width));
    }

    #[test]
    fn settings_search_matches_multi_word_queries_across_titles_keywords_and_pages() {
        assert!(matching_settings("").is_empty());
        assert!(matching_settings("   ").is_empty());
        assert!(matching_settings("fog map").iter().any(|entry| entry.id == "map.fog" && entry.section == Section::Map(MapPage::Layers)));
        assert!(matching_settings("steam flags").iter().any(|entry| entry.id == "folders.game" && entry.section == Section::Folders));
        assert!(matching_settings("release channel").iter().any(|entry| entry.section == Section::About));
        assert!(matching_settings("theme corners").iter().any(|entry| entry.id == "appearance.themes"));
        assert!(matching_settings("nonexistent-xyz-setting").is_empty());
        assert!(matching_settings("reset pages").iter().any(|entry| entry.id == "about.pages" && entry.section == Section::About));
        let aircraft = matching_settings("aircraft");
        assert!(aircraft.iter().any(|entry| entry.title == "Aircraft Missions" && entry.section == Section::Map(MapPage::Layers)), "{aircraft:?}");
        assert!(matching_settings("volume").iter().all(|entry| entry.section == Section::Map(MapPage::Sound)));
        assert!(matching_settings("graphics anti").iter().any(|entry| entry.id == "map.anti_aliasing"), "a page's name finds its settings");
        assert_eq!(marked("Aircraft Missions", "missions"), Some((9, 17)));
        assert_eq!(marked("Aircraft Missions", "flights"), None, "a keyword match marks nothing in the title");
        let counted: Vec<(&str, Section)> = matching_settings("count").iter().map(|entry| (entry.title, entry.section)).collect();
        assert!(counted.contains(&("Countries Shown", Section::Widgets)) && counted.contains(&("Expeditionary Forces Count For", Section::Widgets)), "{counted:?}");
        assert!(matching_settings("triangles").iter().any(|entry| entry.id == "widgets.rank_changes"));
        assert!(matching_settings("center expanded").iter().any(|entry| entry.id == "widgets.expanded_align" && entry.section == Section::Widgets));
        for key in app_state::widget_defaults::Key::ALL {
            let id = crate::settings_widgets::search_id(key);
            assert!(ENTRIES.iter().any(|entry| entry.id == id && entry.title == key.label() && entry.section == Section::Widgets), "{id} is searchable under its own label");
        }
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
                grid: app_state::layout::GridMetrics { row: 16.0, gap: 8.0, least: 300.0 },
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
        assert!(!nodes.iter().any(|(label, ..)| label == RESET_PAGES), "at the defaults there are no changes to undo: {nodes:?}");
        let mut changed = start();
        assert!(changed.step(AppEvent::Pages(app_state::pages::PagesEvent::AddPage)).applied());
        let offered = |nodes: &[(String, bool, Option<egui::Pos2>)], label: &str, not_at: Option<egui::Pos2>| {
            nodes.iter().filter(|(name, disabled, at)| name == label && !disabled && *at != not_at).find_map(|(.., at)| *at).unwrap_or_else(|| panic!("{label} is offered: {nodes:?}"))
        };
        let press = |at: egui::Pos2| {
            let click = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            vec![vec![egui::Event::PointerMoved(at), click(true)], vec![click(false)]]
        };
        let (nodes, _) = frame(&changed, Vec::new());
        let asked_at = offered(&nodes, RESET_PAGES, None);
        let mut acts = Vec::new();
        for events in press(asked_at) {
            acts.extend(frame(&changed, events).1);
        }
        assert!(acts.is_empty(), "the first press only asks: {acts:?}");
        frame(&changed, Vec::new());
        let (asking, _) = frame(&changed, Vec::new());
        assert!(asking.iter().any(|(label, ..)| label == RESET_PAGES_TITLE) && asking.iter().any(|(label, ..)| label == CANCEL), "a menu from the button asks one question: {asking:?}");
        for events in press(offered(&asking, RESET_PAGES, Some(asked_at))) {
            acts.extend(frame(&changed, events).1);
        }
        assert_eq!(acts, [Act::app(AppEvent::Pages(app_state::pages::PagesEvent::ResetPages))], "confirming resets every page");
    }

    #[test]
    fn under_reduced_motion_settings_the_map_rows_and_the_editor_leave_no_frame_animating() {
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let (mut app, _) = App::new(app_state::app::Start {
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
            grid: app_state::layout::GridMetrics { row: 16.0, gap: 8.0, least: 300.0 },
        });
        let game = crate::map_settings::GameSettings::default();
        let mods = crate::map_mods::Mods::default();
        let refused = DraftRefused::default();
        let mut time = 0.0;
        let mut frame = |app: &App, events: Vec<egui::Event>| {
            time += 0.016;
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0));
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), time: Some(time), events, ..Default::default() }, |ui| {
                let map = crate::map_gear::Inputs { game: &game, countries: &[], mods: &mods, visual_notes: Vec::new() };
                let inputs = Inputs { diagnostics: None, map: &map, encoders: None, version: "0.1.0" };
                let mut acts = Vec::new();
                if let Location::Settings(at) = app.location() {
                    modal(ui.ctx(), &kit, app, at, &inputs, &mut BTreeMap::new(), &mut acts);
                }
                let seen = crate::theme_editor::Seen { refused: &refused, fonts: None, uses: &[], inspected: None };
                crate::theme_editor::panel(ui.ctx(), &kit, app, &seen, &mut acts);
            });
            out.textures_delta.clear();
            let nodes: Vec<(String, egui::Pos2)> = out
                .platform_output
                .accesskit_update
                .map(|update| update.nodes.iter().filter_map(|(_, node)| node.label().zip(node.bounds()).map(|(label, at)| (label.to_owned(), egui::pos2(((at.x0 + at.x1) / 2.0) as f32, ((at.y0 + at.y1) / 2.0) as f32)))).collect())
                .unwrap_or_default();
            let still = out.viewport_output.get(&egui::ViewportId::ROOT).is_none_or(|root| root.repaint_delay == std::time::Duration::MAX);
            (still, nodes)
        };
        let mut settles = |app: &App, events: Vec<Vec<egui::Event>>| {
            for one in events {
                frame(app, one);
            }
            (0..5).map(|_| frame(app, Vec::new())).find(|(still, _)| *still).map(|(_, seen)| seen)
        };
        let click = |nodes: &[(String, egui::Pos2)], label: &dyn Fn(&str) -> bool| {
            let at = nodes.iter().find(|(name, _)| label(name)).map(|(_, at)| *at).unwrap_or_else(|| panic!("offered: {:?}", nodes.iter().map(|(name, _)| name).collect::<Vec<_>>()));
            let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            vec![vec![egui::Event::PointerMoved(at), press(true)], vec![press(false)]]
        };
        for at in [Section::Folders, Section::Appearance, Section::Map(MapPage::Graphics), Section::Map(MapPage::Layers), Section::Map(MapPage::Sound), Section::Map(MapPage::VisualMods), Section::Widgets, Section::KeyBindings, Section::About, Section::Map(MapPage::Layers)] {
            app.step(AppEvent::Go(Location::Settings(at)));
            let nodes = settles(&app, Vec::new()).unwrap_or_else(|| panic!("{at:?} under Reduced Motion snaps"));
            if at == Section::KeyBindings {
                assert!(!nodes.iter().any(|(label, _)| label == crate::settings_keys::RESET_ALL));
            }
        }
        let mut keyed = app.settings().value().clone();
        keyed.keys.insert(app_state::keys::Action::Sidebar.id().to_owned(), vec!["Ctrl+K".parse().unwrap()]);
        assert!(app.step(AppEvent::Settings(keyed)).applied());
        app.step(AppEvent::Go(Location::Settings(Section::KeyBindings)));
        let keys = settles(&app, Vec::new()).expect("Key Bindings under Reduced Motion snaps");
        settles(&app, click(&keys, &|name| name == "Change Search, /")).expect("recording starts at once");
        let ctrl_k = |pressed| egui::Event::Key { key: egui::Key::K, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::CTRL };
        let keys = settles(&app, vec![vec![ctrl_k(true)], vec![ctrl_k(false)]]).expect("the Move Key question opens at once");
        assert!(keys.iter().any(|(label, _)| label == crate::settings_keys::MOVE_KEY), "Ctrl+K is Toggle Sidebar's, so the page asks");
        let keys = settles(&app, click(&keys, &|name| name == crate::settings_keys::MOVE_KEY)).expect("Move Key settles at once");
        let keys = settles(&app, click(&keys, &|name| name == crate::settings_keys::RESET_ALL)).expect("the Reset All question opens at once");
        settles(&app, click(&keys, &|name| name == crate::settings_keys::CANCEL)).expect("and closes at once");
        app.step(AppEvent::Go(Location::Settings(Section::Map(MapPage::Layers))));
        let nodes = settles(&app, Vec::new()).expect("back on Layers");
        let nodes = settles(&app, click(&nodes, &|name| name.starts_with("Borders ·"))).expect("opening a layer's parts snaps");
        assert!(nodes.iter().any(|(label, _)| label == "Land Borders"), "the parts open in place");
        let mut draft = app_state::look::built_in_theme(app_state::look::reference());
        draft.id = "theme-1".to_owned();
        assert!(app.step(AppEvent::Theme(ThemeEvent::Begin { base: None, draft, half: Half::Dark })).applied());
        app.step(AppEvent::Go(Location::Map));
        let nodes = settles(&app, Vec::new()).expect("the editor opens at once");
        let nodes = settles(&app, click(&nodes, &|name| name == crate::theme_editor::STYLE)).expect("the tab underline snaps");
        let nodes = settles(&app, click(&nodes, &|name| name == crate::theme_editor::COLOURS)).expect("the tab underline snaps back");
        settles(&app, click(&nodes, &|name| name == crate::theme_editor::ACCENT)).expect("the spotlight comes on at once");
        assert_eq!(crate::theme_editor::asks(&ctx).0.map(|ask| ask.paints.first().copied()), Some(Some(app_base::chrome_host::Paint::Role(scene_style::ColourRole::Accent))), "selecting Accent asks for its uses");
    }

    #[test]
    fn frame_limit_takes_blank_as_no_limit_clamps_numbers_and_refuses_words() {
        assert_eq!(frame_limit(" "), Some(None));
        assert_eq!(frame_limit("144"), Some(Some(144)));
        assert_eq!(frame_limit("2000"), Some(Some(1000)), "a number above the range clamps to 1,000");
        assert_eq!(frame_limit("0"), Some(Some(1)), "a number below the range clamps to 1");
        assert_eq!(frame_limit("59.6"), Some(Some(60)));
        assert_eq!((frame_limit("abc"), frame_limit("fast"), frame_limit("NaN")), (None, None, None), "anything not a number keeps the saved value");
    }

    #[test]
    fn an_encoder_the_probe_could_not_find_carries_its_reason() {
        let found = Encoders { media_foundation: None, ffmpeg: Some("FFmpeg was not found on this computer.".into()) };
        assert_eq!(encoder_unfound(Some(&found), FFMPEG).as_deref(), Some("FFmpeg was not found on this computer."));
        assert_eq!((encoder_unfound(Some(&found), MEDIA_FOUNDATION), encoder_unfound(Some(&found), AUTOMATIC), encoder_unfound(None, FFMPEG)), (None, None, None));
    }

    struct Shown {
        label: String,
        disabled: bool,
        toggled: Option<egui::accesskit::Toggled>,
        description: Option<String>,
        steps: bool,
        clicks: bool,
        focuses: bool,
        ranged: bool,
        at: egui::Pos2,
    }

    fn settings_app(settings: Settings) -> App {
        App::new(app_state::app::Start {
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
        })
        .0
    }

    fn shown_frame(ctx: &egui::Context, kit: &Kit, app: &App, events: Vec<egui::Event>, time: f64) -> Vec<Shown> {
        use egui::accesskit::Action;
        let game = crate::map_settings::GameSettings::default();
        let mods = crate::map_mods::Mods::default();
        let refused = DraftRefused::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), time: Some(time), events, ..Default::default() }, |ui| {
            let map = crate::map_gear::Inputs { game: &game, countries: &[], mods: &mods, visual_notes: Vec::new() };
            let inputs = Inputs { diagnostics: None, map: &map, encoders: None, version: "0.1.0" };
            let mut acts = Vec::new();
            if let Location::Settings(at) = app.location() {
                modal(ui.ctx(), kit, app, at, &inputs, &mut BTreeMap::new(), &mut acts);
            }
            let seen = crate::theme_editor::Seen { refused: &refused, fonts: None, uses: &[], inspected: None };
            crate::theme_editor::panel(ui.ctx(), kit, app, &seen, &mut acts);
        });
        out.textures_delta.clear();
        out.platform_output
            .accesskit_update
            .map(|update| {
                update
                    .nodes
                    .iter()
                    .filter_map(|(_, node)| {
                        let label = node.label()?.to_owned();
                        let at = node.bounds().map_or(egui::Pos2::ZERO, |at| egui::pos2(((at.x0 + at.x1) / 2.0) as f32, ((at.y0 + at.y1) / 2.0) as f32));
                        Some(Shown {
                            label,
                            disabled: node.is_disabled(),
                            toggled: node.toggled(),
                            description: node.description().map(str::to_owned),
                            steps: node.supports_action(Action::Increment) && node.supports_action(Action::Decrement),
                            clicks: node.supports_action(Action::Click),
                            focuses: node.supports_action(Action::Focus),
                            ranged: node.min_numeric_value().is_some() && node.max_numeric_value().is_some(),
                            at,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn settle(ctx: &egui::Context, kit: &Kit, app: &App, time: &mut f64, events: Vec<Vec<egui::Event>>) -> Vec<Shown> {
        let mut shown = Vec::new();
        for one in events.into_iter().chain(std::iter::repeat_with(Vec::new).take(4)) {
            *time += 0.016;
            shown = shown_frame(ctx, kit, app, one, *time);
        }
        shown
    }

    fn press_at(at: egui::Pos2) -> Vec<Vec<egui::Event>> {
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        vec![vec![egui::Event::PointerMoved(at), press(true)], vec![press(false)]]
    }

    fn named<'a>(shown: &'a [Shown], label: &dyn Fn(&str) -> bool) -> &'a Shown {
        shown.iter().find(|node| label(&node.label)).unwrap_or_else(|| panic!("offered: {:?}", shown.iter().map(|node| node.label.as_str()).collect::<Vec<_>>()))
    }

    #[test]
    fn a_part_held_by_an_off_layer_reports_its_saved_value_and_the_reason_it_is_held() {
        use app_state::map_settings::Switch;
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let mut settings = Settings::default();
        settings.map.choices.switches.insert(Switch::Borders, false);
        settings.map.choices.switches.insert(Switch::LandBorders, true);
        let mut app = settings_app(settings);
        app.step(AppEvent::Go(Location::Settings(Section::Map(MapPage::Layers))));
        let mut time = 0.0;
        let shown = settle(&ctx, &kit, &app, &mut time, Vec::new());
        let opener = named(&shown, &|label| label.starts_with("Borders ·")).at;
        let shown = settle(&ctx, &kit, &app, &mut time, press_at(opener));
        let part = named(&shown, &|label| label == "Land Borders");
        assert_eq!(part.toggled, Some(egui::accesskit::Toggled::True), "the held part keeps reporting its saved On, not Off");
        assert!(part.disabled && !part.clicks && !part.focuses, "the held part cannot be changed or reached");
        assert_eq!(part.description.as_deref(), Some(crate::settings_map::held_reason("Borders").as_str()), "the reason it is held is on the node, not only in the hover");
    }

    #[test]
    fn a_held_interface_scale_says_what_applies_and_the_window_size_that_holds_it() {
        assert_eq!(interface_held(175, 100, [1024, 640]), "Held at 100%: the window is 1024 × 640 at 100%, and 175% needs 1400 × 1050. 175% stays chosen and applies when the window is that large.");
        assert_eq!(interface_held(300, 175, [1920, 1080]), "Held at 175%: the window is 1920 × 1080 at 100%, and 300% needs 2400 × 1800. 300% stays chosen and applies when the window is that large.");
    }

    #[test]
    fn the_map_scale_inherited_from_the_game_reports_held_and_offers_no_adjustment() {
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let mut settings = Settings::default();
        settings.map.map_scale = None;
        let mut app = settings_app(settings);
        app.step(AppEvent::Go(Location::Settings(Section::Map(MapPage::Graphics))));
        let mut time = 0.0;
        let shown = settle(&ctx, &kit, &app, &mut time, Vec::new());
        let scale = named(&shown, &|label| label == crate::settings_map::MAP_SCALE);
        assert!(scale.disabled, "Match The Game holds the map scale, so its slider reports disabled");
        assert!(!scale.steps && !scale.clicks, "a held slider offers no step or click");
        let drawn: Vec<String> = crate::menu::sheets(&ctx).iter().flat_map(|sheet| sheet.laid.items.iter()).filter_map(|placed| match &placed.kind {
            crate::menu::Kind::Text { text, .. } => Some(text.clone()),
            _ => None,
        }).collect();
        assert!(drawn.iter().any(|text| text == crate::settings_map::MAP_SCALE_FOLLOWS), "and the row says on its face what governs it and how to take it back: {drawn:?}");
        app.step(AppEvent::Settings(Settings { map: app_state::settings::MapSettings { map_scale: Some(125), ..Settings::default().map }, ..Settings::default() }));
        let shown = settle(&ctx, &kit, &app, &mut time, Vec::new());
        let scale = named(&shown, &|label| label == crate::settings_map::MAP_SCALE);
        assert!(!scale.disabled && scale.steps && scale.ranged, "an editable slider offers Increment and Decrement over its range");
    }

    #[test]
    fn every_volume_slider_steps_by_increment_and_decrement_like_the_timeline() {
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let mut app = settings_app(Settings::default());
        app.step(AppEvent::Go(Location::Settings(Section::Map(MapPage::Sound))));
        let mut time = 0.0;
        let shown = settle(&ctx, &kit, &app, &mut time, Vec::new());
        for (_, label) in crate::map_rows::SOUNDS {
            let volume = named(&shown, &|name| name == *label);
            assert!(volume.steps && volume.ranged, "{label} offers Increment and Decrement over its range");
        }
    }

    #[test]
    fn the_editors_unavailable_clear_backdrop_takes_no_click_or_focus() {
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let mut app = settings_app(Settings::default());
        let mut draft = app_state::look::built_in_theme(app_state::look::reference());
        draft.id = "theme-1".to_owned();
        assert!(app.step(AppEvent::Theme(ThemeEvent::Begin { base: None, draft, half: Half::Dark })).applied());
        app.step(AppEvent::Go(Location::Map));
        let mut time = 0.0;
        let shown = settle(&ctx, &kit, &app, &mut time, Vec::new());
        let style = named(&shown, &|label| label == crate::theme_editor::STYLE).at;
        let shown = settle(&ctx, &kit, &app, &mut time, press_at(style));
        let clear = named(&shown, &|label| label == "Clear");
        assert!(clear.disabled && !clear.clicks && !clear.focuses, "Clear is Not Available Yet, so it is neither clickable nor focusable");
        let solid = named(&shown, &|label| label == "Solid");
        assert!(!solid.disabled && solid.clicks, "the available backdrops stay choosable");
    }

    #[test]
    fn the_colour_pickers_hue_saturation_and_value_adjust_without_a_pointer() {
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let mut app = settings_app(Settings::default());
        let mut draft = app_state::look::built_in_theme(app_state::look::reference());
        draft.id = "theme-1".to_owned();
        assert!(app.step(AppEvent::Theme(ThemeEvent::Begin { base: None, draft, half: Half::Dark })).applied());
        app.step(AppEvent::Go(Location::Map));
        let mut time = 0.0;
        let shown = settle(&ctx, &kit, &app, &mut time, Vec::new());
        let swatch = named(&shown, &|label| label.starts_with(crate::theme_editor::CHOOSE_A_COLOUR)).at;
        let shown = settle(&ctx, &kit, &app, &mut time, press_at(swatch));
        for channel in ["Hue", "Saturation", "Value"] {
            let node = named(&shown, &|label| label == channel);
            assert!(node.steps && node.ranged && node.focuses, "{channel} is a named adjustable control reachable by keys");
        }
    }
}

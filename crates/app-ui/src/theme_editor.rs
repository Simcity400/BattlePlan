use app_base::chrome_host::{InspectAsk, Inspected, Paint, UsageAsk, Use};
use app_state::app::{App, AppEvent};
use app_state::files::ImageUse;
use app_state::settings::{Backdrop, Corner, CornerRole, FontRole, Ground, Half, ImageLook, Panels, Pattern, Settings, StoredImage, Theme, ThemeEditor, ThemeEvent, ThemeHalf};
use egui::{Pos2, Rect, Sense, Vec2};
use scene_style::{ColourRole, FloatingSurface, Hsv, SpaceRole, Srgb8, TypeRole};
use taffy::prelude::*;

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, Size};
use crate::icons::Icon;
use crate::menu::build::{Segments, Steps};
use crate::menu::{Kind as Mark, Look, Menu, build};
use crate::settings_page::{DraftRefused, eased, since};

pub const EDIT_THEME: &str = "Edit Theme";
pub const THEME_NOT_USABLE: &str = "Theme Not Usable";
pub const CREATE_THEME: &str = "Create Theme";
pub const SAVE_CHANGES: &str = "Save Changes";
pub const CANCEL: &str = "Cancel";
pub const INSPECT: &str = "Inspect";
pub const MINIMISE: &str = "Minimise";
pub const RESTORE: &str = "Restore";
pub const CLOSE: &str = "Close";
pub const NAME: &str = "Name";
pub const COLOURS: &str = "Colours";
pub const SIMPLE: &str = "Simple";
pub const ADVANCED: &str = "Advanced";
pub const FILTER: &str = "Filter Colours";
pub const BACKGROUND: &str = "Background";
pub const ACCENT: &str = "Accent";
pub const GLOW: &str = "Glow";
pub const CONTRAST: &str = "Contrast";
pub const DERIVED: &str = "Derived";
pub const CHART_COLOURS: &str = "Chart Colours";
pub const MORE_SERIES: &str = "More";
pub const FEWER_SERIES: &str = "Fewer";
pub const COLOUR_BLIND_SAFE_LABEL: &str = "Colour-Blind Safe";
pub const COLOUR_BLIND_SAFE: &str = "Every pair stays apart for colour-blind viewers.";
pub const BACK_TO_DERIVED: &str = "Back To Derived";
pub const STYLE: &str = "Style";
pub const BACKDROP: &str = "Backdrop";
pub const MAIN_VIEW: &str = "Main View Backdrop";
pub const AMBIENT: &str = "Ambient";
pub const SOLID: &str = "Solid";
pub const IMAGE: &str = "Image";
pub const SAME: &str = "Same";
pub const SAME_TIP: &str = "The main view shows the window's backdrop.";
pub const DIM: &str = "Dim";
pub const BLUR: &str = "Blur";
pub const BACKDROP_IMAGE: &str = "Backdrop Image";
pub const ADD_IMAGE: &str = "Add Image…";
pub const REMOVE_IMAGE: &str = "Delete Image";
pub const REMOVE_IMAGE_TITLE: &str = "Delete this image from BattlePlan? Themes that show it draw a solid backdrop until you choose another.";
pub const IMAGES_STORED: &str = "PNG images are kept in BattlePlan's data folder, on this computer only.";
pub const CLEAR_NOT_YET: &str = "Not Available Yet";
pub const PATTERN: &str = "Pattern";
pub const PANELS: &str = "Panels";
pub const GLASS: &str = "Widget Glass";
pub const CORNERS: &str = "Corners";
pub const EACH_CORNER: &str = "Each Corner";
pub const FONTS: &str = "Fonts";
pub const FIND_FONT: &str = "Find A Font";
pub const ROUND: &str = "Round";
pub const CHOOSE_A_COLOUR: &str = "Choose A Colour";
pub const HEX: &str = "HEX";
pub const HUE: &str = "Hue";
pub const MODE: &str = "Mode";
pub const HALF: &str = "Light Or Dark";
pub const LIGHT: &str = "Light";
pub const DARK: &str = "Dark";
pub const ADD: &str = "Add";
pub const ADD_VARIANT_TIP: &str = "Add this variant, starting from the other variant's accent and glow.";
pub const DISCARD: &str = "Discard Changes";
pub const DISCARD_UNNAMED: &str = "Discard this theme's changes?";
pub const SATURATION: &str = "Saturation";
pub const VALUE: &str = "Value";
const DEGREES_HIGH: f64 = chrome_controls::access::DEGREES;
const PERCENT_HIGH: f64 = chrome_controls::access::PERCENT;
const HUE_STEP: f32 = (1.0 / chrome_controls::access::DEGREES) as f32;
const PLANE_STEP: f32 = (1.0 / chrome_controls::access::PERCENT) as f32;
pub const RGB: &str = "RGB";
pub const OPACITY: &str = "Opacity";

pub fn shown_series() -> usize {
    scene_style::BuiltInTheme::all().iter().flat_map(|theme| theme.halves.iter().map(|half| half.series.len())).max().unwrap_or_default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pick {
    Background,
    Accent,
    Glow,
    Role(ColourRole),
    Series(usize),
}

impl Pick {
    pub fn label(self) -> String {
        match self {
            Pick::Background => BACKGROUND.to_owned(),
            Pick::Accent => ACCENT.to_owned(),
            Pick::Glow => GLOW.to_owned(),
            Pick::Role(role) => role_label(role),
            Pick::Series(slot) => format!("Chart Colour {}", slot + 1),
        }
    }
}

pub fn role_label(role: ColourRole) -> String {
    role.name().split('-').map(|word| word.chars().next().map(|first| first.to_uppercase().chain(word.chars().skip(1)).collect::<String>()).unwrap_or_default()).collect::<Vec<_>>().join(" ")
}

pub fn uses_label(count: usize) -> String {
    widget_core::format::counted(count, "Use", "Uses")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Colours,
    Style,
}

#[derive(Clone, Debug, Default)]
struct State {
    at: Option<Pos2>,
    size: Option<Vec2>,
    resize_inset: Option<Vec2>,
    minimised: bool,
    advanced: bool,
    tab: Tab,
    each_corner: bool,
    selected: Option<Pick>,
    inspecting: bool,
    filter: String,
    more_series: bool,
    opened: Option<f64>,
    picker: Option<Pick>,
    still: Option<(Pos2, f64)>,
    shown: Vec<Use>,
    full: f32,
    drawn: bool,
}

pub struct Seen<'a> {
    pub refused: &'a DraftRefused,
    pub fonts: Option<&'a [scene_text::InstalledFamily]>,
    pub uses: &'a [Use],
    pub inspected: Option<&'a Inspected>,
}

pub fn id() -> egui::Id {
    egui::Id::new("theme editor")
}

fn state_id() -> egui::Id {
    egui::Id::new("theme editor state")
}

fn asks_id() -> egui::Id {
    egui::Id::new("theme editor asks")
}

type Asks = (Option<UsageAsk>, Option<InspectAsk>, Vec<Rect>);

pub fn asks(ctx: &egui::Context) -> Asks {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|data| data.get_temp::<(u64, Asks)>(asks_id())).filter(|(at, _)| at.saturating_add(1) >= pass).map(|(_, asks)| asks).unwrap_or_default()
}

fn half_of(theme: &Theme, half: Half) -> &ThemeHalf {
    theme.half(half).or_else(|| theme.half(half.other())).unwrap_or_else(|| reference_half(half))
}

fn reference_half(half: Half) -> &'static ThemeHalf {
    static HALVES: std::sync::OnceLock<Theme> = std::sync::OnceLock::new();
    let reference = HALVES.get_or_init(|| app_state::look::built_in_theme(app_state::look::reference()));
    match half {
        Half::Dark => reference.dark.as_deref(),
        Half::Light => reference.light.as_deref(),
    }
    .unwrap_or_else(|| unreachable!("every built-in theme has both variants"))
}

/// A new variant for `half`: the reference theme's canvas for that scheme, with the other variant's accent and glow.
pub fn new_variant(theme: &Theme, half: Half) -> Theme {
    let mut values = reference_half(half).clone();
    if let Some(other) = theme.half(half.other()) {
        values.accent.clone_from(&other.accent);
        values.glow.clone_from(&other.glow);
    }
    values.colours.clear();
    values.series.clear();
    theme.with_half(half, Some(values))
}

fn input_text(half: &ThemeHalf, pick: Pick) -> Option<&str> {
    match pick {
        Pick::Background => Some(&half.canvas),
        Pick::Accent => Some(&half.accent),
        Pick::Glow => Some(&half.glow),
        Pick::Role(role) => half.colours.get(role.name()).map(String::as_str),
        Pick::Series(slot) => half.series.get(&slot).map(String::as_str),
    }
}

fn drawn(kit: &Kit, pick: Pick) -> Option<scene_style::Colour> {
    match pick {
        Pick::Role(role) => Some(kit.tokens.colour(role)),
        Pick::Series(slot) => kit.tokens.series.slot(slot),
        Pick::Background => Some(kit.tokens.colour(ColourRole::SurfaceCanvas)),
        Pick::Accent => Some(kit.tokens.colour(ColourRole::Accent)),
        Pick::Glow => None,
    }
}

fn current(kit: &Kit, half: &ThemeHalf, pick: Pick) -> Option<scene_style::Colour> {
    input_text(half, pick).and_then(|text| app_state::look::parse_colour(text).ok()).or_else(|| drawn(kit, pick))
}

fn mapped(pick: Pick) -> &'static [ColourRole] {
    match pick {
        Pick::Background => &[ColourRole::SurfaceCanvas],
        Pick::Accent => &[ColourRole::Accent],
        Pick::Glow => &[ColourRole::BackdropGlowA, ColourRole::BackdropGlowB],
        Pick::Role(_) | Pick::Series(_) => &[],
    }
}

pub fn paints(tokens: &scene_style::Tokens, half: &ThemeHalf, pick: Pick) -> Vec<Paint> {
    match pick {
        Pick::Role(role) => vec![Paint::Role(role)],
        Pick::Series(slot) => vec![Paint::Series(slot)],
        Pick::Background | Pick::Accent | Pick::Glow => {
            let value = input_text(half, pick).and_then(|text| app_state::look::parse_colour(text).ok());
            let mut roles: Vec<ColourRole> = Vec::new();
            for input in [Pick::Background, Pick::Accent, Pick::Glow] {
                let same = input == pick || value.is_some_and(|value| input_text(half, input).and_then(|text| app_state::look::parse_colour(text).ok()) == Some(value));
                if same {
                    for role in mapped(input) {
                        if !roles.contains(role) {
                            roles.push(*role);
                        }
                    }
                }
            }
            if let Some(value) = value {
                for role in ColourRole::ALL {
                    if tokens.colour(role) == value && !roles.contains(&role) {
                        roles.push(role);
                    }
                }
            }
            roles.into_iter().map(Paint::Role).collect()
        }
    }
}

fn with_colour(theme: &Theme, half: Half, pick: Pick, colour: Option<scene_style::Colour>) -> Theme {
    let mut next = theme.clone();
    let Some(target) = next.half_mut(half) else { return next };
    let text = colour.map(app_state::look::colour_text);
    match (pick, text) {
        (Pick::Background, Some(text)) => target.canvas = text,
        (Pick::Accent, Some(text)) => target.accent = text,
        (Pick::Glow, Some(text)) => target.glow = text,
        (Pick::Role(role), Some(text)) => {
            target.colours.insert(role.name().to_owned(), text);
        }
        (Pick::Role(role), None) => {
            target.colours.remove(role.name());
        }
        (Pick::Series(slot), Some(text)) => {
            target.series.insert(slot, text);
        }
        (Pick::Series(slot), None) => {
            target.series.remove(&slot);
        }
        (Pick::Background | Pick::Accent | Pick::Glow, None) => {}
    }
    next
}

fn edit(acts: &mut Vec<Act>, theme: Theme) {
    acts.push(Act::app(AppEvent::Theme(ThemeEvent::Edit(theme))));
}

fn ink_of(colour: scene_style::Colour) -> scene_marks::Color {
    colour.into()
}

pub use app_state::look::{hex_of, opacity_of, typed_hex, typed_opacity};

fn swatch(m: &mut Menu<'_>, id: egui::Id, size: f32, colour: Option<scene_style::Colour>, label: &str) -> egui::Response {
    m.colour_button(id, size, colour.map(ink_of), label)
}

fn drafted_field(m: &mut Menu<'_>, id: egui::Id, label: &str, shown: &str, width: f32) -> Option<String> {
    let ctx = m.ctx();
    let mut draft = crate::popovers::drafted(&ctx, id, shown.to_owned());
    let response = m.boxed(Style { size: taffy::Size { width: length(width), height: auto() }, flex_shrink: 0.0, ..build::row(0.0) }, |m| m.field(id, &mut draft, label, "", None));
    crate::popovers::keep(&ctx, id, &draft);
    (response.lost_focus() && draft.trim() != shown).then_some(draft)
}

fn colour_fields(m: &mut Menu<'_>, id: egui::Id, label: &str, colour: Option<scene_style::Colour>) -> Option<scene_style::Colour> {
    let c = m.kit.c;
    let Some(base) = colour else {
        return drafted_field(m, id.with("hex"), &format!("{label} {HEX}"), "", c.builder_hex_width).and_then(|text| typed_hex(&text, 1.0));
    };
    if base.alpha >= 1.0 {
        return drafted_field(m, id.with("hex"), &format!("{label} {HEX}"), &hex_of(base), c.builder_hex_width).and_then(|text| typed_hex(&text, 1.0));
    }
    let gap = m.kit.space(SpaceRole::Xs);
    let opacity_width = c.builder_alpha_hex_width - c.builder_hex_width;
    let mut chosen = None;
    m.row(gap, |m| {
        if let Some(text) = drafted_field(m, id.with("hex"), &format!("{label} {HEX}"), &hex_of(base), c.builder_hex_width - gap) {
            chosen = typed_hex(&text, base.alpha);
        }
        if let Some(text) = drafted_field(m, id.with("opacity"), &format!("{label} {OPACITY}"), &opacity_of(base), opacity_width) {
            chosen = chosen.or_else(|| typed_opacity(&text, base));
        }
    });
    chosen
}

fn knob(m: &mut Menu<'_>, left: f32, top: f32) {
    let c = m.kit.c;
    let size = c.builder_picker_knob_size;
    let half = f32::midpoint(size, 0.0);
    m.add(
        Style { position: Position::Absolute, inset: taffy::Rect { left: length(left - half), right: auto(), top: length(top - half), bottom: auto() }, size: build::sq(size, size), ..Default::default() },
        Mark::Plate { fill: None, line: Some((c.overlay_ink, 1.0)), width: c.focus_stroke, radius: half },
    );
}

fn steps(response: &egui::Response, vertical: bool) -> Option<f32> {
    if !response.has_focus() {
        return chrome_controls::access::stepped(&response.ctx, response.id).map(|by| by as f32);
    }
    let filter = if vertical { egui::EventFilter { vertical_arrows: true, ..Default::default() } } else { egui::EventFilter { horizontal_arrows: true, ..Default::default() } };
    response.ctx.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
    let (down, up) = if vertical { (egui::Key::ArrowDown, egui::Key::ArrowUp) } else { (egui::Key::ArrowLeft, egui::Key::ArrowRight) };
    let keys = response.ctx.input(|input| (input.key_pressed(down), input.key_pressed(up)));
    match keys {
        (true, false) => Some(-1.0),
        (false, true) => Some(1.0),
        _ => chrome_controls::access::stepped(&response.ctx, response.id).map(|by| by as f32),
    }
}

fn channel(response: &egui::Response, label: &str, value: f32, high: f64, unit: &str) {
    let shown = (f64::from(value) * high).round();
    chrome_controls::access::adjustable(response, label, chrome_controls::access::Range { value: shown, low: 0.0, high, step: 1.0 }, &format!("{shown}{unit}"), chrome_controls::Availability::Open);
}

fn plane(m: &mut Menu<'_>, id: egui::Id, hsv: &mut Hsv, hue: bool) -> bool {
    let c = m.kit.c;
    let height = if hue { c.builder_hue_height } else { c.builder_picker_plane_height };
    let radius = m.kit.tokens.radius.get(c.control_radius);
    let mut changed = false;
    let (response, ()) = m.hit(id, Look::Bare, Sense::click_and_drag(), Style { size: taffy::Size { width: auto(), height: length(height) }, ..Default::default() }, |m, response| {
        let rect = response.rect;
        if let Some(at) = response.interact_pointer_pos()
            && rect.width() > 0.0
            && (response.dragged() || response.clicked())
        {
            let x = ((at.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            if hue {
                hsv.h = x;
            } else {
                hsv.s = x;
                hsv.v = 1.0 - ((at.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
            }
            response.request_focus();
            changed = true;
        }
        let unit = if hue { HUE_STEP } else { PLANE_STEP };
        if let Some(by) = steps(response, false) {
            if hue {
                hsv.h = (hsv.h + by * unit).clamp(0.0, 1.0);
            } else {
                hsv.s = (hsv.s + by * unit).clamp(0.0, 1.0);
            }
            changed = true;
        }
        m.add(Style { size: taffy::Size { width: percent(1.0), height: length(height) }, ..Default::default() }, Mark::Spectrum { hue: (!hue).then_some(hsv.h) });
        let (left, top) = if hue { (hsv.h * rect.width(), f32::midpoint(height, 0.0)) } else { (hsv.s * rect.width(), (1.0 - hsv.v) * height) };
        knob(m, left, top);
        if !hue {
            let value_id = id.with("value");
            m.keyed(value_id, Style { position: Position::Absolute, inset: taffy::Rect { left: length(0.0), right: length(0.0), top: length(0.0), bottom: length(0.0) }, ..Default::default() }, Mark::Box);
            let value = m.interact(value_id, Sense::focusable_noninteractive());
            let vertical = steps(response, true).or_else(|| steps(&value, true).or_else(|| steps(&value, false)));
            if let Some(by) = vertical {
                hsv.v = (hsv.v + by * PLANE_STEP).clamp(0.0, 1.0);
                changed = true;
            }
            channel(&value, VALUE, hsv.v, PERCENT_HIGH, widget_core::format::PERCENT_SIGN);
            m.focus_ring(&value, radius);
        }
        m.focus_ring(response, radius);
    });
    if hue {
        channel(&response, HUE, hsv.h, DEGREES_HIGH, "°");
    } else {
        channel(&response, SATURATION, hsv.s, PERCENT_HIGH, widget_core::format::PERCENT_SIGN);
    }
    changed
}

fn picker_id(pick: Pick) -> egui::Id {
    egui::Id::new(("theme editor picker", pick))
}

pub(crate) fn colour_picker(m: &mut Menu<'_>, id: egui::Id, colour: Option<scene_style::Colour>) -> Option<scene_style::Colour> {
    let c = m.kit.c;
    let ctx = m.ctx();
    let base = colour.unwrap_or(scene_style::Colour::opaque(Srgb8::new(0, 0, 0)));
    let hsv_key = id.with("hsv");
    let mut hsv = ctx.data(|data| data.get_temp::<(Srgb8, Hsv)>(hsv_key)).filter(|(held, _)| *held == base.srgb).map_or_else(|| Hsv::of(base.srgb), |(_, hsv)| hsv);
    let mut chosen = None;
    let gap = c.builder_picker_gap;
    m.boxed(Style { padding: taffy::Rect { left: length(m.kit.space(SpaceRole::Xs)), right: length(m.kit.space(SpaceRole::Xs)), top: length(gap), bottom: length(gap) }, ..build::column(gap) }, |m| {
        let moved = plane(m, id.with("plane"), &mut hsv, false) | plane(m, id.with("hue"), &mut hsv, true);
        if moved {
            chosen = Some(scene_style::Colour::new(hsv.srgb(), base.alpha));
        }
        m.row(gap, |m| {
            m.boxed(build::grow(build::column(m.kit.menu.compact_pad)), |m| {
                m.text(HEX, c.group_font, c.quiet_ink);
                let hex_id = id.with("hex");
                let shown = colour.map(hex_of).unwrap_or_default();
                let mut draft = crate::popovers::drafted(&ctx, hex_id, shown.clone());
                let response = m.field(hex_id, &mut draft, HEX, "", None);
                crate::popovers::keep(&ctx, hex_id, &draft);
                if response.lost_focus() && draft.trim() != shown {
                    chosen = typed_hex(&draft, base.alpha);
                }
            });
            m.boxed(build::grow(build::column(m.kit.menu.compact_pad)), |m| {
                m.text(RGB, c.group_font, c.quiet_ink);
                let shown = colour.map(|colour| format!("{}, {}, {}", colour.srgb.r, colour.srgb.g, colour.srgb.b)).unwrap_or_default();
                let rgb_id = id.with("rgb");
                let mut draft = crate::popovers::drafted(&ctx, rgb_id, shown.clone());
                let response = m.field(rgb_id, &mut draft, RGB, "", None);
                crate::popovers::keep(&ctx, rgb_id, &draft);
                if response.lost_focus() && draft != shown {
                    let parts: Vec<Option<u8>> = draft.split(',').map(|part| part.trim().parse::<u8>().ok()).collect();
                    if let [Some(r), Some(g), Some(b)] = parts[..] {
                        chosen = Some(scene_style::Colour::new(Srgb8::new(r, g, b), base.alpha));
                    }
                }
            });
        });
    });
    let next = chosen.map_or(base.srgb, |colour| colour.srgb);
    if chosen.is_some() && hsv.srgb() != next {
        hsv = Hsv::of(next);
    }
    ctx.data_mut(|data| data.insert_temp(hsv_key, (next, hsv)));
    chosen
}

struct Field<'a> {
    pick: Pick,
    badge: Option<(String, ColourRole)>,
    resettable: bool,
    usage: &'a str,
}

fn colour_row(m: &mut Menu<'_>, state: &mut State, field: &Field<'_>, (theme, half): (&Theme, Half), acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let values = half_of(theme, half);
    let colour = current(&m.kit, values, field.pick);
    let selected = state.selected == Some(field.pick);
    let radius = m.kit.tokens.radius.get(c.control_radius);
    let kind = if selected { Mark::Plate { fill: Some((c.row_selected_band, 1.0)), line: Some((c.focus_line, 1.0)), width: c.control_stroke, radius } } else { Mark::Box };
    let gap = m.kit.space(SpaceRole::Sm);
    let key = egui::Id::new(("theme editor row", field.pick));
    let label = field.pick.label();
    let mut select = false;
    let mut toggle_picker = false;
    let holder = m.add(build::column(0.0), kind);
    let (row, ()) = m.inside(holder, |m| m.hit(key, Look::Bare, Sense::click(), Style { size: taffy::Size { width: auto(), height: length(c.builder_row_height) }, padding: build::pad(m.kit.space(SpaceRole::Xs), 0.0), ..build::row(gap) }, |m, _| {
        let (name, ()) = m.hit(key.with("name"), Look::Bare, Sense::click(), build::grow(build::row(0.0)), |m, _| {
            m.label(&label, TypeRole::Body, if selected { c.overlay_ink } else { c.quiet_ink }, false);
        });
        name.widget_info(|| {
            let mut info = egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label.as_str());
            info.selected = Some(selected);
            info
        });
        let name = if field.usage.is_empty() { name } else { kit_ui::on_hover_tooltip(name, &m.kit, field.usage, true) };
        select |= name.clicked();
        if let Some((badge, ink)) = &field.badge {
            m.text(badge, TypeRole::Data, *ink);
        }
        let edited = field.resettable && input_text(values, field.pick).is_some();
        if edited {
            let dot = c.calendar_dot_size;
            m.add(build::centred(build::fixed(dot, dot)), Mark::Shape { fill: Some(c.guide_line), line: None, radius: f32::midpoint(dot, 0.0), corners: scene_marks::Corners::ROUND });
            if m.icon_button(key.with("reset"), Icon::Undo, &format!("{BACK_TO_DERIVED}: {label}"), false, chrome_controls::Availability::Open).clicked() {
                edit(acts, with_colour(theme, half, field.pick, None));
            }
        }
        let opened = swatch(m, key.with("swatch"), c.builder_swatch_size, colour, &format!("{CHOOSE_A_COLOUR}: {label}"));
        toggle_picker |= opened.clicked();
        let hex_id = egui::Id::new(("theme editor hex", field.pick, half));
        if let Some(typed) = colour_fields(m, hex_id, &label, colour) {
            edit(acts, with_colour(theme, half, field.pick, Some(typed)));
        }
        if m.ctx().memory(|memory| memory.focused().is_some_and(|focused| focused == hex_id.with("hex") || focused == hex_id.with("opacity"))) && !selected {
            state.selected = Some(field.pick);
        }
    }));
    select |= row.clicked();
    if toggle_picker {
        state.selected = Some(field.pick);
        state.picker = if state.picker == Some(field.pick) { None } else { Some(field.pick) };
    } else if select {
        state.selected = if selected { None } else { Some(field.pick) };
        if !selected && state.picker.is_some_and(|open| open != field.pick) {
            state.picker = None;
        }
    }
    let ctx = m.ctx();
    let open = state.picker == Some(field.pick);
    let (changed, before) = since(&ctx, picker_id(field.pick).with("since"), &open);
    let progress = if before.is_some() { eased(&ctx, &m.kit, m.kit.tokens.motion.settle, changed) } else { 1.0 };
    let shown = if open { progress } else { 1.0 - progress };
    if shown <= 0.0 {
        return;
    }
    let clip = picker_id(field.pick).with("clip");
    let full = m.prev_scroll(clip).map_or(c.builder_picker_plane_height + c.builder_hue_height + m.kit.field().height + m.kit.button(Size::Small).height, |(_, content, _)| content);
    let mut chosen = None;
    m.scroll(clip, full * shown, |m| chosen = colour_picker(m, picker_id(field.pick), colour));
    if let Some(chosen) = chosen {
        edit(acts, with_colour(theme, half, field.pick, Some(chosen)));
    }
}

fn hairline(m: &mut Menu<'_>) {
    let hairline = m.kit.hairline();
    m.add(Style { size: taffy::Size { width: auto(), height: length(hairline) }, flex_shrink: 0.0, ..Default::default() }, Mark::Rule);
}

fn heading(m: &mut Menu<'_>, title: &str, detail: Option<&str>, trailing: impl FnOnce(&mut Menu<'_>)) {
    let c = m.kit.c;
    m.space(c.builder_section_gap);
    let gap = m.kit.space(SpaceRole::Sm);
    m.row(gap, |m| {
        m.text(title, TypeRole::BodyStrong, c.overlay_ink);
        if let Some(detail) = detail {
            m.text(detail, TypeRole::Label, c.quiet_ink);
        }
        m.filler();
        m.row(gap, trailing);
    });
    m.space(m.kit.space(SpaceRole::Xs));
}

fn labelled(m: &mut Menu<'_>, label: &str, add: impl FnOnce(&mut Menu<'_>)) {
    let c = m.kit.c;
    let gap = m.kit.space(SpaceRole::Sm);
    let style = Style { min_size: taffy::Size { width: auto(), height: length(c.builder_row_height) }, ..build::row(gap) };
    m.boxed(style, |m| {
        m.boxed(Style { size: taffy::Size { width: length(c.builder_label_width), height: auto() }, flex_shrink: 0.0, ..build::row(0.0) }, |m| m.label(label, TypeRole::Body, c.quiet_ink, false));
        let controls = Style { justify_content: JustifyContent::FLEX_END, ..build::grow(build::row(gap)) };
        m.boxed(controls, add);
    });
}

fn above(m: &mut Menu<'_>, label: &str, add: impl FnOnce(&mut Menu<'_>)) {
    let c = m.kit.c;
    m.column(m.kit.space(SpaceRole::Xs), |m| {
        m.label(label, TypeRole::Body, c.quiet_ink, false);
        add(m);
    });
    m.space(m.kit.space(SpaceRole::Sm));
}

fn slider(m: &mut Menu<'_>, id: egui::Id, label: &str, value: f32, range: std::ops::RangeInclusive<f32>, text: &dyn Fn(f64) -> String) -> Option<f32> {
    let mut moved = f64::from(value);
    let steps = Steps { low: f64::from(*range.start()), high: f64::from(*range.end()), step: 1.0, text };
    let response = m.range_wide(id, &mut moved, &steps, label, chrome_controls::Availability::Open);
    response.changed().then_some(moved as f32)
}

fn contrast_badge(kit: &Kit, role: ColourRole) -> Option<(String, ColourRole)> {
    (role.group() == "Text").then(|| {
        let canvas = kit.tokens.colour(ColourRole::SurfaceCanvas);
        let ground = if role == ColourRole::TextOnAccent { kit.tokens.colour(ColourRole::Accent).over(canvas) } else { kit.tokens.colour(ColourRole::GlassPanelFlat).over(canvas) };
        let ink = kit.tokens.colour(role).over(ground);
        let ratio = scene_style::contrast_ratio(ink.srgb, ground.srgb);
        let clears = f64::from(ratio) >= scene_style::TEXT_FLOOR;
        (format!("{ratio:.1}:1"), if clears { kit.c.positive_ink } else { kit.c.error_ink })
    })
}

fn strip(m: &mut Menu<'_>, colours: &[scene_marks::Color]) {
    let c = m.kit.c;
    m.samples(colours, c.builder_chip_height);
    m.space(m.kit.space(SpaceRole::Xs));
}

fn gate(m: &mut Menu<'_>, refused: Option<&str>, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let gap = m.kit.space(SpaceRole::Xs);
    m.space(gap);
    m.row(gap, |m| match refused {
        Some(why) => {
            let shown = chrome_controls::status::failure(THEME_NOT_USABLE, "", why);
            let press = m.boxed(build::grow(build::column(0.0)), |m| m.status(egui::Id::new("theme editor refused"), &shown));
            acts.extend(crate::components::status_act(press, &shown, || None));
        }
        None => {
            let (safe, ()) = m.hit(egui::Id::new("theme editor gate"), Look::Bare, Sense::hover(), build::row(gap), |m, _| {
                m.icon(Icon::Check, c.popover_small_icon_size, c.positive_ink, false);
                m.text(COLOUR_BLIND_SAFE_LABEL, TypeRole::Label, c.positive_ink);
            });
            let kit = m.kit.clone();
            kit_ui::on_hover_tooltip(safe, &kit, COLOUR_BLIND_SAFE, true);
        }
    });
}

fn colours(m: &mut Menu<'_>, state: &mut State, (theme, half, refused): (&Theme, Half, Option<&str>), acts: &mut Vec<Act>) {
    let c = m.kit.c;
    m.space(m.kit.space(SpaceRole::Sm));
    remove_variant(m, theme, half, acts);
    m.space(m.kit.space(SpaceRole::Sm));
    let modes = [SIMPLE, ADVANCED];
    if let Some(at) = m.segments(egui::Id::new("theme editor mode"), &Segments::new(MODE, &modes, Some(usize::from(state.advanced))).full().sliding()) {
        state.advanced = at == 1;
    }
    m.space(m.kit.space(SpaceRole::Sm));
    let row = |m: &mut Menu<'_>, state: &mut State, pick: Pick, acts: &mut Vec<Act>, usage: &str| {
        let badge = match pick {
            Pick::Role(role) => contrast_badge(&m.kit, role),
            _ => None,
        };
        let resettable = matches!(pick, Pick::Role(_) | Pick::Series(_));
        colour_row(m, state, &Field { pick, badge, resettable, usage }, (theme, half), acts);
    };
    if !state.advanced {
        row(m, state, Pick::Background, acts, ColourRole::SurfaceCanvas.usage());
        row(m, state, Pick::Accent, acts, ColourRole::Accent.usage());
        row(m, state, Pick::Glow, acts, ColourRole::BackdropGlowB.usage());
        labelled(m, CONTRAST, |m| {
            let values = half_of(theme, half);
            let range = f32::from(*app_state::look::CONTRAST.start())..=f32::from(*app_state::look::CONTRAST.end());
            if let Some(value) = slider(m, egui::Id::new("theme editor contrast"), CONTRAST, f32::from(values.contrast), range, &|value: f64| format!("{}", value.round()))
                && value.round() as u8 != values.contrast
            {
                let mut next = theme.clone();
                if let Some(target) = next.half_mut(half) {
                    target.contrast = value.round() as u8;
                }
                edit(acts, next);
            }
        });
        m.space(m.kit.space(SpaceRole::Sm));
        m.text(DERIVED, c.group_font, c.quiet_ink);
        m.space(m.kit.space(SpaceRole::Xs));
        let derived = [ColourRole::GlassPanelFlat, ColourRole::TextPrimary, ColourRole::TextSecondary, ColourRole::TextTertiary, ColourRole::HairlineStrong, ColourRole::Positive, ColourRole::Negative, ColourRole::Warning];
        let derived = derived.map(|role| ink_of(m.kit.tokens.colour(role)));
        strip(m, &derived);
        let series: Vec<scene_marks::Color> = (0..shown_series()).filter_map(|slot| m.kit.tokens.series.slot(slot)).map(ink_of).collect();
        strip(m, &series);
        gate(m, refused, acts);
        return;
    }
    let filter_id = egui::Id::new("theme editor filter");
    m.field(filter_id, &mut state.filter, FILTER, FILTER, Some(Icon::Search));
    let query = state.filter.trim().to_lowercase();
    let wanted = |role: ColourRole| query.is_empty() || role_label(role).to_lowercase().contains(&query) || role.group().to_lowercase().contains(&query) || role.usage().to_lowercase().contains(&query);
    let mut groups: Vec<&'static str> = Vec::new();
    for role in ColourRole::ALL {
        if !groups.contains(&role.group()) {
            groups.push(role.group());
        }
    }
    for group in groups {
        let roles: Vec<ColourRole> = ColourRole::ALL.into_iter().filter(|role| role.group() == group && wanted(*role)).collect();
        if roles.is_empty() {
            continue;
        }
        m.space(m.kit.space(SpaceRole::Sm));
        m.row(m.kit.space(SpaceRole::Xs), |m| {
            m.text(group, c.group_font, c.quiet_ink);
            m.text(&roles.len().to_string(), TypeRole::Label, c.quiet_ink);
        });
        for role in roles {
            row(m, state, Pick::Role(role), acts, role.usage());
        }
    }
    if query.is_empty() || CHART_COLOURS.to_lowercase().contains(&query) {
        m.space(m.kit.space(SpaceRole::Sm));
        let total = m.kit.tokens.series.len();
        let shown = if state.more_series { total } else { shown_series().min(total) };
        let rest = total.saturating_sub(shown_series());
        let mut flip = false;
        m.row(m.kit.space(SpaceRole::Xs), |m| {
            m.text(CHART_COLOURS, c.group_font, c.quiet_ink);
            m.text(&format!("{shown} Of {total}"), TypeRole::Label, c.quiet_ink);
            m.filler();
            if rest > 0 {
                flip = m.button_as(egui::Id::new("theme editor more series"), Kind::Quiet, Size::Small, None, if state.more_series { FEWER_SERIES } else { MORE_SERIES }, true).clicked();
            }
        });
        if flip {
            state.more_series = !state.more_series;
        }
        for slot in 0..shown {
            row(m, state, Pick::Series(slot), acts, "");
        }
    }
    gate(m, refused, acts);
}

fn choice<T: PartialEq + Copy>(m: &mut Menu<'_>, id: &str, current: T, options: &[(T, &str)], mut set: impl FnMut(T)) {
    let labels: Vec<&str> = options.iter().map(|(_, name)| *name).collect();
    let selected = options.iter().position(|(value, _)| *value == current);
    if let Some(at) = m.segments(egui::Id::new(("theme editor choice", id)), &Segments::new(id, &labels, selected).full())
        && let Some((value, _)) = options.get(at)
        && *value != current
    {
        set(*value);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum GroundKind {
    Same,
    Ambient,
    Solid,
    Image,
    Clear,
}

fn kind_of(backdrop: Option<&Backdrop>) -> GroundKind {
    match backdrop {
        None => GroundKind::Same,
        Some(Backdrop::Ambient) => GroundKind::Ambient,
        Some(Backdrop::Solid) => GroundKind::Solid,
        Some(Backdrop::Image(_)) => GroundKind::Image,
        Some(Backdrop::Clear) => GroundKind::Clear,
    }
}

/// Which backdrop a control edits: the whole window's, or the main view's own.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Place {
    Window,
    Main,
}

impl Place {
    fn image_use(self) -> ImageUse {
        match self {
            Place::Window => ImageUse::Backdrop,
            Place::Main => ImageUse::MainBackdrop,
        }
    }

    fn ground(self, theme: &Theme) -> Option<Ground> {
        match self {
            Place::Window => Some(app_state::look::ground(theme)),
            Place::Main => theme.style.main.clone(),
        }
    }

    fn with(self, theme: &Theme, ground: Option<Ground>) -> Theme {
        let mut next = theme.clone();
        match (self, ground) {
            (Place::Window, Some(ground)) => {
                next.style.backdrop = ground.backdrop;
                next.style.image = ground.image;
            }
            (Place::Window, None) => {}
            (Place::Main, ground) => next.style.main = ground,
        }
        next
    }
}

fn ground_controls(m: &mut Menu<'_>, place: Place, theme: &Theme, settings: &Settings, acts: &mut Vec<Act>) {
    let library = settings.backdrops.as_slice();
    let current = place.ground(theme);
    let kind = kind_of(current.as_ref().map(|ground| &ground.backdrop));
    let (kinds, labels, tips): (&[GroundKind], &[&str], &[&str]) = match place {
        Place::Window => (&[GroundKind::Ambient, GroundKind::Solid, GroundKind::Image, GroundKind::Clear], &[AMBIENT, SOLID, IMAGE, "Clear"], &["", "", "", CLEAR_NOT_YET]),
        Place::Main => (&[GroundKind::Same, GroundKind::Ambient, GroundKind::Solid, GroundKind::Image], &[SAME, AMBIENT, SOLID, IMAGE], &[SAME_TIP, "", "", ""]),
    };
    let held: Vec<usize> = kinds.iter().position(|kind| *kind == GroundKind::Clear).into_iter().collect();
    let title = match place {
        Place::Window => BACKDROP,
        Place::Main => MAIN_VIEW,
    };
    let picked = m.segments(egui::Id::new(("theme editor ground", place)), &Segments::new(title, labels, kinds.iter().position(|at| *at == kind)).full().tips(tips).held(&held));
    let image = current.as_ref().map_or_else(ImageLook::default, |ground| ground.image);
    let ground = |backdrop: Backdrop| Some(Ground { backdrop, image });
    match picked.map(|at| kinds[at]).filter(|picked| *picked != kind) {
        Some(GroundKind::Same) => edit(acts, place.with(theme, None)),
        Some(GroundKind::Ambient) => edit(acts, place.with(theme, ground(Backdrop::Ambient))),
        Some(GroundKind::Solid) => edit(acts, place.with(theme, ground(Backdrop::Solid))),
        Some(GroundKind::Image) => match library.last() {
            Some(last) => edit(acts, place.with(theme, ground(Backdrop::Image(last.name.clone())))),
            None => acts.push(Act::PickImage(place.image_use())),
        },
        Some(GroundKind::Clear) | None => {}
    }
    let Some(Ground { backdrop: Backdrop::Image(chosen), image }) = current else { return };
    m.space(m.kit.space(SpaceRole::Xs));
    images(m, place, theme, (settings, &chosen), acts);
    let with_image = |image: ImageLook| place.with(theme, Some(Ground { backdrop: Backdrop::Image(chosen.clone()), image }));
    labelled(m, DIM, |m| {
        let range = f32::from(*app_state::look::DIM.start())..=f32::from(*app_state::look::DIM.end());
        if let Some(value) = slider(m, egui::Id::new(("theme editor dim", place)), DIM, f32::from(image.dim), range, &crate::settings_page::percent_readout)
            && value.round() as u8 != image.dim
        {
            edit(acts, with_image(ImageLook { dim: value.round() as u8, ..image }));
        }
    });
    labelled(m, BLUR, |m| {
        let range = f32::from(*app_state::look::BLUR.start())..=f32::from(*app_state::look::BLUR.end());
        if let Some(value) = slider(m, egui::Id::new(("theme editor blur", place)), BLUR, f32::from(image.blur), range, &|value: f64| format!("{} px", value.round()))
            && value.round() as u8 != image.blur
        {
            edit(acts, with_image(ImageLook { blur: value.round() as u8, ..image }));
        }
    });
}

fn images(m: &mut Menu<'_>, place: Place, theme: &Theme, (settings, chosen): (&Settings, &str), acts: &mut Vec<Act>) {
    let library = settings.backdrops.as_slice();
    let c = m.kit.c;
    let gap = m.kit.space(SpaceRole::Xs);
    let (w, h) = (c.builder_thumb_width, c.builder_thumb_height);
    let radius = m.kit.tokens.radius.get(c.control_radius);
    let columns = ((m.kit.c.builder_width - c.builder_pad_x - c.builder_pad_x + gap) / (w + gap)).floor().max(1.0) as usize;
    let mut tiles: Vec<Option<&StoredImage>> = library.iter().map(Some).collect();
    tiles.push(None);
    for row in tiles.chunks(columns) {
        m.row(gap, |m| {
            for tile in row {
                let tile_style = Style { size: build::sq(w, h), flex_shrink: 0.0, padding: build::pad(c.control_stroke, c.control_stroke), ..build::centred(build::column(gap)) };
                match tile {
                    Some(image) => {
                        let id = egui::Id::new(("backdrop image", place, image.name.as_str()));
                        let selected = image.name == chosen;
                        let (response, ()) = m.hit(id, Look::Tile { selected, filled: false }, Sense::click(), tile_style, |m, _| {
                            m.add(Style { size: build::sq(w - c.control_stroke * 4.0, h - c.control_stroke * 4.0), ..Default::default() }, Mark::Art { art: app_base::art::stored(&image.name, &image.label), radius });
                        });
                        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, selected, format!("{BACKDROP_IMAGE}: {}", image.label)));
                        let response = kit_ui::on_hover_tooltip(response, &m.kit, &image.label, true);
                        if response.clicked() && !selected {
                            let mut ground = place.ground(theme).unwrap_or_else(|| app_state::look::ground(theme));
                            ground.backdrop = Backdrop::Image(image.name.clone());
                            edit(acts, place.with(theme, Some(ground)));
                        }
                        let remove = m.icon_button(id.with("remove"), Icon::Trash, &format!("{REMOVE_IMAGE}: {}", image.label), true, chrome_controls::Availability::Open);
                        if crate::settings_page::confirm_from(m, id.with("confirm"), &remove, remove.clicked(), REMOVE_IMAGE_TITLE, REMOVE_IMAGE) {
                            crate::settings_page::change(acts, settings.without_backdrop(&image.name));
                            acts.push(Act::ForgetImage(image.name.clone()));
                        }
                    }
                    None => {
                        let id = egui::Id::new(("backdrop add image", place));
                        let (response, ()) = m.hit(id, Look::Tile { selected: false, filled: false }, Sense::click(), tile_style, |m, _| {
                            m.icon(Icon::Image, c.popover_small_icon_size, c.quiet_ink, false);
                            m.text(ADD_IMAGE, TypeRole::Label, c.quiet_ink);
                        });
                        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, ADD_IMAGE));
                        if response.clicked() {
                            acts.push(Act::PickImage(place.image_use()));
                        }
                    }
                }
            }
        });
    }
    m.text(IMAGES_STORED, TypeRole::Label, c.quiet_ink);
}

fn style(m: &mut Menu<'_>, state: &mut State, theme: &Theme, (installed, settings): (Option<&[scene_text::InstalledFamily]>, &Settings), acts: &mut Vec<Act>) {
    let s = &theme.style;
    m.space(m.kit.space(SpaceRole::Sm));
    let with = |edit: &dyn Fn(&mut Theme)| {
        let mut next = theme.clone();
        edit(&mut next);
        next
    };
    above(m, BACKDROP, |m| ground_controls(m, Place::Window, theme, settings, acts));
    above(m, MAIN_VIEW, |m| ground_controls(m, Place::Main, theme, settings, acts));
    above(m, PATTERN, |m| {
        choice(m, PATTERN, s.pattern, &[(Pattern::None, "None"), (Pattern::Grid, "Grid"), (Pattern::Grain, "Grain"), (Pattern::Contours, "Contours"), (Pattern::Scanlines, "Scan")], |pattern| edit(acts, with(&|t| t.style.pattern = pattern)));
    });
    above(m, PANELS, |m| {
        choice(m, PANELS, s.panels, &[(Panels::Glass, "Glass"), (Panels::Flat, "Flat"), (Panels::Outlined, "Outlined")], |panels| edit(acts, with(&|t| t.style.panels = panels)));
    });
    labelled(m, GLASS, |m| {
        let range = f32::from(*app_state::look::GLASS.start())..=f32::from(*app_state::look::GLASS.end());
        if let Some(value) = slider(m, egui::Id::new("theme editor glass"), GLASS, f32::from(s.glass), range, &crate::settings_page::percent_readout)
            && value.round() as u8 != s.glass
        {
            edit(acts, with(&|t| t.style.glass = value.round() as u8));
        }
    });
    heading(m, OPACITY, None, |_| {});
    for kind in FloatingSurface::ALL {
        let label = match kind {
            FloatingSurface::Menu => "Menus",
            FloatingSurface::Hover => "Hovers",
            FloatingSurface::Popup => "Popups",
            FloatingSurface::Dialog => "Settings & Dialogs",
        };
        labelled(m, label, |m| {
            let range = app_state::look::OPACITY;
            let range = f32::from(*range.start())..=f32::from(*range.end());
            let current = s.opacity.get(kind);
            let id = egui::Id::new(("theme editor opacity", kind));
            if let Some(value) = slider(m, id, label, f32::from(current), range, &crate::settings_page::percent_readout)
                && value.round() as u8 != current
            {
                edit(acts, with(&|t| t.style.opacity = s.opacity.with(kind, value.round() as u8)));
            }
        });
    }
    corners(m, state, theme, acts);
    fonts(m, theme, installed, acts);
}

fn corners(m: &mut Menu<'_>, state: &mut State, theme: &Theme, acts: &mut Vec<Act>) {
    let corners = theme.style.corners;
    let mut flip = false;
    heading(m, CORNERS, None, |m| {
        flip = m.disclosure_button(egui::Id::new("theme editor each corner"), EACH_CORNER, state.each_corner).clicked();
    });
    if flip {
        state.each_corner = !state.each_corner;
    }
    labelled(m, "Scale", |m| {
        let range = f32::from(*app_state::look::CORNER_SCALE.start())..=f32::from(*app_state::look::CORNER_SCALE.end());
        if let Some(value) = slider(m, egui::Id::new("theme editor corners"), CORNERS, f32::from(corners.scale), range, &crate::settings_page::percent_readout)
            && value.round() as u16 != corners.scale
        {
            let mut next = theme.clone();
            next.style.corners.scale = value.round() as u16;
            edit(acts, next);
        }
    });
    if !state.each_corner {
        return;
    }
    let round_at = app_state::look::CORNER_MAX + 1;
    for role in CornerRole::ALL {
        labelled(m, role.label(), |m| {
            let now = corners.get(role);
            let at = match now {
                Corner::Points(points) => points,
                Corner::Round => round_at,
            };
            let readout = |value: f64| if value.round() >= f64::from(round_at) { ROUND.to_owned() } else { format!("{} px", value.round()) };
            if let Some(value) = slider(m, egui::Id::new(("theme editor corner", role.label())), role.label(), f32::from(at), 0.0..=f32::from(round_at), &readout) {
                let picked = value.round() as u8;
                let corner = if picked >= round_at { Corner::Round } else { Corner::Points(picked) };
                if corner != now {
                    let mut next = theme.clone();
                    next.style.corners = corners.with(role, corner);
                    edit(acts, next);
                }
            }
        });
    }
}

fn families(installed: Option<&[scene_text::InstalledFamily]>) -> (Vec<(String, String)>, usize) {
    let mut names: Vec<String> = vec![app_state::look::BUNDLED_FONT.to_owned()];
    for face in scene_text::theme_faces() {
        if !names.iter().any(|name| name == face.family) {
            names.push(face.family.to_owned());
        }
    }
    let bundled = names.len();
    for family in installed.unwrap_or_default() {
        if !names.contains(&family.name) {
            names.push(family.name.clone());
        }
    }
    (names.into_iter().map(|name| (name.clone(), name)).collect(), bundled)
}

fn fonts(m: &mut Menu<'_>, theme: &Theme, installed: Option<&[scene_text::InstalledFamily]>, acts: &mut Vec<Act>) {
    heading(m, FONTS, None, |_| {});
    let (options, bundled) = families(installed);
    let rules = [bundled.saturating_sub(1)];
    let marks = build::Marks { rules: if options.len() > bundled { &rules } else { &[] }, find: Some(FIND_FONT), ..build::Marks::default() };
    let width = m.kit.c.settings_select_width;
    for role in FontRole::ALL {
        labelled(m, role.label(), |m| {
            let now = theme.style.fonts.get(role);
            let current = if now.trim().is_empty() { app_state::look::BUNDLED_FONT.to_owned() } else { now.to_owned() };
            if let Some(family) = m.select_marked(egui::Id::new(("theme editor font", role)), role.label(), &current, &options, width, &marks) {
                let mut next = theme.clone();
                next.style.fonts = theme.style.fonts.with(role, &family);
                edit(acts, next);
            }
        });
    }
}

/// Leave the editor from `button`: at once when nothing is unsaved, after a confirmation otherwise.
fn leave(m: &mut Menu<'_>, button: &egui::Response, (app, theme): (&App, &Theme), acts: &mut Vec<Act>) {
    let cancel = || Act::app(AppEvent::Theme(ThemeEvent::Cancel));
    if app.theme().unsaved().is_none() {
        if button.clicked() {
            acts.push(cancel());
        }
        return;
    }
    let name = theme.name.trim();
    let title = if name.is_empty() { DISCARD_UNNAMED.to_owned() } else { format!("Discard changes to “{name}”?") };
    if crate::settings_page::confirm_from(m, button.id.with("discard"), button, button.clicked(), &title, DISCARD) {
        acts.push(cancel());
    }
}

fn variant_label(theme: &Theme, half: Half) -> String {
    let word = if half == Half::Light { LIGHT } else { DARK };
    if theme.has(half) { word.to_owned() } else { format!("{ADD} {word}") }
}

fn variants(m: &mut Menu<'_>, theme: &Theme, half: Half, acts: &mut Vec<Act>) {
    let order = [Half::Light, Half::Dark];
    let labels = order.map(|at| variant_label(theme, at));
    let names: Vec<&str> = labels.iter().map(String::as_str).collect();
    let tips = order.map(|at| if theme.has(at) { "" } else { ADD_VARIANT_TIP });
    let at = order.iter().position(|at| *at == half);
    let Some(picked) = m.segments(egui::Id::new(("theme editor choice", "half")), &Segments::new(HALF, &names, at).tips(&tips)).map(|at| order[at]).filter(|picked| *picked != half) else { return };
    if !theme.has(picked) {
        edit(acts, new_variant(theme, picked));
    }
    acts.push(Act::app(AppEvent::Theme(ThemeEvent::Half(picked))));
}

fn remove_variant(m: &mut Menu<'_>, theme: &Theme, half: Half, acts: &mut Vec<Act>) {
    if !theme.has(half.other()) {
        return;
    }
    let word = if half == Half::Light { LIGHT } else { DARK };
    let label = format!("Remove {word} Variant");
    let id = egui::Id::new("theme editor remove variant");
    let button = m.button_as(id, Kind::Quiet, Size::Small, Some(Icon::Trash), &label, true);
    let title = format!("Remove the {} variant? When you save, the theme keeps only its {} colours.", half.word(), half.other().word());
    if crate::settings_page::confirm_from(m, id.with("confirm"), &button, button.clicked(), &title, &label) {
        edit(acts, theme.with_half(half, None));
    }
}

fn tabs(m: &mut Menu<'_>, state: &mut State) {
    let c = m.kit.c;
    let ctx = m.ctx();
    let gap = m.kit.space(SpaceRole::Md);
    let row_key = egui::Id::new("theme editor tabs");
    let tab_key = |tab: Tab| row_key.with(("tab", tab == Tab::Style));
    let held = m.keyed(row_key, Style { size: taffy::Size { width: auto(), height: length(c.builder_tab_height) }, ..build::row(gap) }, Mark::Box);
    m.inside(held, |m| {
        for (tab, label) in [(Tab::Colours, COLOURS), (Tab::Style, STYLE)] {
            let current = state.tab == tab;
            let response = m.underline_tab(tab_key(tab), label, current, c.builder_tab_height);
            if response.clicked() {
                state.tab = tab;
            }
        }
        let place = |tab: Tab| match (m.prev_rect(row_key), m.prev_rect(tab_key(tab))) {
            (Some(row), Some(at)) => Some((at.left() - row.left(), at.width())),
            _ => None,
        };
        let (switched, before) = since(&ctx, row_key.with("since"), &state.tab);
        let to = place(state.tab);
        let from = before.and_then(place).or(to);
        if let (Some((x1, w1)), Some((x0, w0))) = (to, from) {
            let t = if before.is_some() { eased(&ctx, &m.kit, m.kit.tokens.motion.settle, switched) } else { 1.0 };
            let (x, w) = (x0 + (x1 - x0) * t, w0 + (w1 - w0) * t);
            let stroke = c.builder_tab_stroke;
            m.add(Style { position: Position::Absolute, inset: taffy::Rect { left: length(x), right: auto(), top: length(c.builder_tab_height - stroke), bottom: auto() }, size: taffy::Size { width: length(w), height: length(stroke) }, ..Default::default() }, Mark::Fill { role: c.overlay_ink, radius: 0.0, opacity: 1.0 });
        }
    });
    hairline(m);
}

fn header_button(m: &mut Menu<'_>, id: egui::Id, icon: Icon, label: &str, pressed: bool) -> egui::Response {
    m.icon_toggle(id, icon, label, pressed, chrome_controls::Availability::Open)
}

fn inspect(ctx: &egui::Context, kit: &Kit, state: &mut State, seen: &Seen<'_>, skip: &[Rect]) -> (Option<InspectAsk>, Option<(Use, String)>) {
    let screen = ctx.content_rect();
    let shield = egui::Area::new(id().with("inspect")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| ui.allocate_response(screen.size(), Sense::click()));
    let now = ctx.input(|input| input.time);
    let pointer = ctx.input(|input| input.pointer.hover_pos()).filter(|at| !skip.iter().any(|own| own.contains(*at)));
    let found = seen.inspected.filter(|inspected| pointer == Some(inspected.at)).and_then(|inspected| inspected.found);
    let mut ask = None;
    if let Some(at) = pointer {
        let moved = state.still.is_none_or(|(held, _)| held != at);
        if moved {
            state.still = Some((at, now));
        }
        let showing = seen.inspected.is_some_and(|inspected| inspected.found.is_some());
        let delay = f64::from(scene_style::Motion { duration_ms: kit.c.inspect_hover_delay_ms, easing: kit.tokens.motion.hover.easing }.seconds());
        let since = state.still.map_or(now, |(_, at)| at);
        if showing || now - since >= delay {
            ask = Some(InspectAsk { at, skip: skip.to_vec() });
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((delay - (now - since)).max(0.0)));
        }
    } else {
        state.still = None;
    }
    if shield.inner.clicked() {
        if let Some((role, _)) = found {
            let simple = [Pick::Background, Pick::Accent, Pick::Glow].into_iter().find(|pick| !state.advanced && mapped(*pick).contains(&role));
            match simple {
                Some(pick) => state.selected = Some(pick),
                None => {
                    state.selected = Some(Pick::Role(role));
                    state.advanced = true;
                    state.filter.clear();
                }
            }
            state.tab = Tab::Colours;
        }
        state.inspecting = false;
        state.still = None;
    }
    (ask, found.map(|(role, shown)| (shown, role_label(role))))
}

pub fn closing(ctx: &egui::Context, kit: &Kit, app: &App) {
    if matches!(app.theme(), ThemeEditor::Editing { .. }) {
        return;
    }
    if ctx.data(|data| data.get_temp::<State>(state_id())).is_some() {
        crate::menu::host::ghost(ctx, kit, id());
    }
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| {
        data.remove::<State>(state_id());
        data.insert_temp(asks_id(), (pass, Asks::default()));
    });
}

pub fn panel(ctx: &egui::Context, kit: &Kit, app: &App, seen: &Seen<'_>, acts: &mut Vec<Act>) {
    let pass = ctx.cumulative_pass_nr();
    let ThemeEditor::Editing { base, draft, half } = app.theme() else {
        closing(ctx, kit, app);
        return;
    };
    let (theme, half) = (draft, *half);
    let c = kit.c;
    let mut state = ctx.data(|data| data.get_temp::<State>(state_id())).unwrap_or_default();
    let now = ctx.input(|input| input.time);
    let opened = *state.opened.get_or_insert_with(|| now + crate::menu::host::ghost_left(ctx, Some(crate::settings_page::modal_id())).unwrap_or(0.0));
    let screen = ctx.content_rect();
    let top = screen.top() + c.bar_row_height + c.popover_gap;
    let width = if state.minimised { c.builder_minimised_width } else { state.size.map_or(c.builder_width, |size| size.x).max(c.builder_min_width) };
    let most = (screen.bottom() - top - c.builder_margin).max(c.builder_min_height);
    let rise = (1.0 - eased(ctx, kit, kit.tokens.motion.overlay_in, opened)) * c.modal_in_offset;
    let fade = eased(ctx, kit, kit.tokens.motion.overlay_in, opened);
    let at = state.at.unwrap_or_else(|| Pos2::new(screen.right() - width - c.builder_margin, top));
    let at = Pos2::new(at.x.clamp(screen.left(), (screen.right() - width).max(screen.left())), at.y.clamp(screen.top(), (screen.bottom() - c.builder_header_height).max(screen.top())));
    let title = if base.is_some() { EDIT_THEME } else { CREATE_THEME };
    let refusal = match half {
        Half::Dark => seen.refused.dark.as_deref(),
        Half::Light => seen.refused.light.as_deref(),
    };
    let laid = crate::menu::host::last_laid(ctx, id());
    let shown_height = laid.as_ref().map_or(c.builder_header_height, |laid| laid.size.1);
    let mut panel_rect = Rect::from_min_size(at, Vec2::new(width, shown_height));
    let resize_id = id().with("resize");
    if let Some(resize) = ctx.read_response(resize_id) {
        if resize.drag_started() {
            state.resize_inset = ctx.input(|input| input.pointer.press_origin()).map(|press| panel_rect.max - press);
        }
        if (resize.dragged() || resize.drag_stopped())
            && let (Some(inset), Some(pointer)) = (state.resize_inset, resize.interact_pointer_pos())
        {
            let min = Vec2::new(c.builder_min_width, c.builder_min_height);
            let max = Vec2::new(screen.right() - at.x, (screen.bottom() - at.y).min(most));
            let size = (pointer + inset - at).min(max).max(min);
            if size != panel_rect.size() {
                state.at = Some(at);
                state.size = Some(size);
                panel_rect.max = at + size;
            }
        }
        if resize.drag_stopped() {
            state.resize_inset = None;
        }
    }
    let width = panel_rect.width();
    let skip = vec![panel_rect.expand(c.popover_gap)];
    let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape)) && !ctx.memory(|memory| memory.focused().is_some_and(|focused| egui::text_edit::TextEditState::load(ctx, focused).is_some()));
    let (inspect_ask, hover) = if state.inspecting {
        if escape {
            state.inspecting = false;
            state.selected = None;
            state.still = None;
            (None, None)
        } else {
            inspect(ctx, kit, &mut state, seen, &skip)
        }
    } else {
        if escape && state.selected.is_some() {
            state.selected = None;
            state.picker = None;
        }
        (None, None)
    };
    let values = half_of(theme, half);
    let usage = state.selected.map(|pick| UsageAsk { paints: paints(&kit.tokens, values, pick), skip: skip.clone() });
    let visible = state.selected.is_some() && !state.inspecting;
    let (changed, before) = since(ctx, id().with("spotlight"), &visible);
    let motion = if visible { kit.tokens.motion.overlay_in } else { kit.tokens.motion.overlay_out };
    let progress = if before.is_some() { eased(ctx, kit, motion, changed) } else { 1.0 };
    let opacity = if visible { progress } else { 1.0 - progress };
    if visible {
        state.shown = seen.uses.to_vec();
    } else if opacity <= 0.0 {
        state.shown.clear();
    }
    crate::menu::host::spot(ctx, crate::spotlight::Overlay { cuts: state.shown.clone(), opacity, hover });
    let count = state.selected.map(|pick| (pick, seen.uses.len()));
    let shape = crate::menu::Surface { id: id(), label: title, order: egui::Order::Foreground, padding: Vec2::ZERO, width: Some(width), min_width: width, max_height: Some(most), interactable: true, scrim: false, radius: Some(c.overlay_radius), material: scene_style::FloatingSurface::Dialog, elevation: Some(c.modal_elevation) };
    let scope = kit_ui::PopoverScope::opened(!state.drawn, kit_ui::keyboard_led(ctx));
    let floating = kit.floating();
    let (min_changed, min_before) = since(ctx, id().with("minimised"), &state.minimised);
    let folding = if min_before.is_some() { eased(ctx, kit, kit.tokens.motion.settle, min_changed) } else { 1.0 };
    let full = state.size.map_or(state.full.max(c.builder_header_height), |size| size.y.max(c.builder_min_height)).min(most);
    let height = match (state.minimised, folding < 1.0) {
        (true, true) => Some(full + (c.builder_header_height - full) * folding),
        (true, false) => Some(c.builder_header_height),
        (false, true) => Some(c.builder_header_height + (full - c.builder_header_height) * folding),
        (false, false) => state.size.map(|size| size.y.max(c.builder_min_height).min(most)),
    };
    if now < opened {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(opened - now));
        ctx.data_mut(|data| {
            data.insert_temp(asks_id(), (pass, (usage, inspect_ask, vec![panel_rect])));
            data.insert_temp(state_id(), state);
        });
        return;
    }
    let hosted = crate::menu::surface(ctx, &floating, &shape, scope, fade, |_| Pos2::new(at.x, at.y + rise), |m| {
        let outer = Style { size: taffy::Size { width: auto(), height: height.map_or_else(auto, length) }, max_size: taffy::Size { width: auto(), height: length(most) }, ..build::column(0.0) };
        m.boxed(outer, |m| {
            let gap = m.kit.space(SpaceRole::Sm);
            let head = Style { size: taffy::Size { width: auto(), height: length(c.builder_header_height) }, padding: build::pad(c.builder_pad_x, 0.0), flex_shrink: 0.0, ..build::row(gap) };
            let mut buttons: Vec<Rect> = Vec::new();
            let (drag, ()) = m.hit(id().with("drag"), Look::Bare, Sense::drag(), head, |m, _| {
                m.text(title, TypeRole::BodyStrong, c.overlay_ink);
                if let (Some((pick, uses)), false) = (count, state.minimised) {
                    m.text(&format!("{} · ", pick.label()), TypeRole::Label, c.quiet_ink);
                    m.crossfade(id().with("count"), &uses_label(uses), TypeRole::Label, c.quiet_ink);
                }
                m.filler();
                if !state.minimised {
                    let inspect = header_button(m, id().with("inspect button"), Icon::Target, INSPECT, state.inspecting);
                    buttons.push(inspect.rect);
                    if inspect.clicked() {
                        state.inspecting = !state.inspecting;
                        state.still = None;
                    }
                }
                let fold = if state.minimised { RESTORE } else { MINIMISE };
                let minimise = m.icon_button(id().with("minimise"), if state.minimised { Icon::ChevronDown } else { Icon::Minus }, fold, false, chrome_controls::Availability::Open);
                buttons.push(minimise.rect);
                if minimise.clicked() {
                    state.minimised = !state.minimised;
                }
                let close = m.icon_button(id().with("close"), Icon::Close, CLOSE, false, chrome_controls::Availability::Open);
                buttons.push(close.rect);
                leave(m, &close, (app, theme), acts);
            });
            let spoken = match (count, state.minimised) {
                (Some((pick, uses)), false) => format!("{title} · {} · {}", pick.label(), uses_label(uses)),
                _ => title.to_owned(),
            };
            drag.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, spoken.as_str()));
            let on_button = drag.ctx.input(|input| input.pointer.press_origin()).is_some_and(|origin| buttons.iter().any(|rect| rect.contains(origin)));
            if drag.dragged() && !on_button {
                state.at = Some(at + drag.drag_delta());
            }
            if state.minimised && folding >= 1.0 {
                return;
            }
            hairline(m);
            let xs = m.kit.space(SpaceRole::Xs);
            m.boxed(Style { padding: build::pad(c.builder_pad_x, m.kit.space(SpaceRole::Sm)), flex_shrink: 0.0, ..build::row(xs) }, |m| {
                let name_id = id().with("name");
                let ctx = m.ctx();
                let mut name = crate::popovers::drafted(&ctx, name_id, theme.name.clone());
                let response = m.field(name_id, &mut name, NAME, NAME, None);
                crate::popovers::keep(&ctx, name_id, &name);
                if response.lost_focus() && name != theme.name {
                    let mut next = theme.clone();
                    next.name = name;
                    edit(acts, next);
                }
                variants(m, theme, half, acts);
            });
            m.boxed(Style { padding: build::pad(c.builder_pad_x, 0.0), flex_shrink: 0.0, ..build::column(0.0) }, |m| tabs(m, &mut state));
            let body_most = (most - c.builder_header_height - c.builder_header_height - c.builder_header_height - c.builder_tab_height).max(0.0);
            m.scroll(id().with("body"), body_most, |m| {
                m.boxed(Style { padding: taffy::Rect { left: length(c.builder_pad_x), right: length(c.builder_pad_x), top: length(0.0), bottom: length(c.builder_section_gap) }, ..build::column(xs) }, |m| match state.tab {
                    Tab::Colours => colours(m, &mut state, (theme, half, refusal), acts),
                    Tab::Style => style(m, &mut state, theme, (seen.fonts, app.settings().value()), acts),
                });
            });
            hairline(m);
            let foot = Style { size: taffy::Size { width: auto(), height: length(c.builder_header_height) }, padding: build::pad(c.builder_pad_x, 0.0), justify_content: JustifyContent::FLEX_END, flex_shrink: 0.0, ..build::row(c.button_gap) };
            m.boxed(foot, |m| {
                let cancel = m.button_as(id().with("cancel"), Kind::Secondary, Size::Small, None, CANCEL, true);
                leave(m, &cancel, (app, theme), acts);
                let save = if base.is_some() { SAVE_CHANGES } else { CREATE_THEME };
                if m.button_as(id().with("save"), Kind::Primary, Size::Small, None, save, true).clicked() {
                    acts.push(Act::app(AppEvent::Theme(ThemeEvent::Save)));
                }
            });
            let grip = m.kit.icon_button().hit;
            let corner = Style { position: Position::Absolute, inset: taffy::Rect { left: auto(), right: length(0.0), top: auto(), bottom: length(0.0) }, size: build::sq(grip, grip), ..Default::default() };
            let (resize, ()) = m.hit(resize_id, Look::Bare, Sense::drag(), corner, |_, _| {});
            if resize.hovered() || resize.dragged() {
                resize.ctx.set_cursor_icon(egui::CursorIcon::ResizeNwSe);
            }
        });
    });
    state.drawn = true;
    if !state.minimised && folding >= 1.0 {
        state.full = hosted.rect.height();
    }
    let mut own = vec![hosted.rect];
    own.extend(skip);
    ctx.data_mut(|data| {
        data.insert_temp(asks_id(), (pass, (usage, inspect_ask, own)));
        data.insert_temp(state_id(), state);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens() -> scene_style::Tokens {
        scene_style::Tokens::resolve(&scene_style::Theme::built_in(scene_style::Mode::Dark), scene_style::Scale::new(1.0).expect("a unit scale"))
    }

    #[test]
    fn advanced_probes_the_selected_role_and_simple_every_role_holding_the_input_value() {
        let theme = app_state::look::built_in_theme(app_state::look::reference());
        let half = theme.half(Half::Dark).expect("a built-in theme has a dark variant");
        let live = tokens();
        assert_eq!(paints(&live, half, Pick::Role(ColourRole::AccentSoft)), vec![Paint::Role(ColourRole::AccentSoft)]);
        assert_eq!(paints(&live, half, Pick::Series(3)), vec![Paint::Series(3)]);
        let accent = paints(&live, half, Pick::Accent);
        assert_eq!(accent.first(), Some(&Paint::Role(ColourRole::Accent)));
        let shares = app_state::look::parse_colour(&half.glow).ok() == app_state::look::parse_colour(&half.accent).ok();
        assert_eq!(accent.contains(&Paint::Role(ColourRole::BackdropGlowA)), shares, "Accent probes Glow's roles too when the two inputs hold one value");
        let background = paints(&live, half, Pick::Background);
        assert_eq!(background.first(), Some(&Paint::Role(ColourRole::SurfaceCanvas)));
    }

    fn editor_frames(ctx: &egui::Context, kit: &Kit) -> impl FnMut(Vec<egui::Event>, Option<&Inspected>) -> Vec<(String, Pos2)> {
        let (mut app, _) = App::new(app_state::app::Start {
            catalogue: crate::catalogue::build(),
            pages: app_state::notice::Restored::Missing,
            settings: app_state::notice::Restored::Read(app_state::settings::Settings::default()),
            notes: app_state::notice::Restored::Missing,
            updates_off: None,
            content_ready: true,
            launch: None,
            session: app_state::settings::Folders::default(),
            set_aside: app_state::settings::Folders::default(),
            paths: app_state::settings::PathSyntax::Unix,
            grid: app_state::layout::GridMetrics { row: 16.0, gap: 8.0, least: 300.0 },
        });
        let mut draft = app_state::look::built_in_theme(app_state::look::reference());
        draft.id = "theme-1".to_owned();
        assert!(app.step(AppEvent::Theme(ThemeEvent::Begin { base: None, draft, half: Half::Dark })).applied());
        let refused = DraftRefused::default();
        let mut time = 0.0;
        move |events: Vec<egui::Event>, inspected: Option<&Inspected>| {
            time += 0.05;
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1600.0, 1000.0));
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), time: Some(time), events, ..Default::default() }, |ui| {
                let seen = Seen { refused: &refused, fonts: None, uses: &[], inspected };
                panel(ui.ctx(), kit, &app, &seen, &mut Vec::new());
            });
            out.textures_delta.clear();
            out.platform_output.accesskit_update.map(|update| update.nodes.iter().filter_map(|(_, node)| node.label().zip(node.bounds()).map(|(label, at)| (label.to_owned(), Pos2::new(((at.x0 + at.x1) / 2.0) as f32, ((at.y0 + at.y1) / 2.0) as f32)))).collect::<Vec<_>>()).unwrap_or_default()
        }
    }

    #[test]
    fn resizing_the_theme_editor_tracks_its_bottom_right_corner_from_the_press() {
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let mut frame = editor_frames(&ctx, &kit);
        let rect = || asks(&ctx).2[0];
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame(Vec::new(), None);
        frame(vec![egui::Event::PointerMoved(Pos2::new(100.0, 100.0))], None);
        let before = rect();
        let grip = before.max - Vec2::splat(5.0);
        frame(vec![egui::Event::PointerMoved(grip), button(grip, true)], None);
        frame(Vec::new(), None);
        assert_eq!(rect(), before, "the trip to the grip is outside the drag");
        let delta = Vec2::new(-32.0, 48.0);
        frame(vec![egui::Event::PointerMoved(grip + delta)], None);
        assert_eq!(rect(), Rect::from_min_max(before.min, before.max + delta));
        let past_min = grip - before.size();
        frame(vec![egui::Event::PointerMoved(past_min)], None);
        assert_eq!(rect().size(), Vec2::new(kit.c.builder_min_width, kit.c.builder_min_height));
        frame(vec![egui::Event::PointerMoved(grip), button(grip, false)], None);
        assert_eq!(rect(), before, "returning to the start after crossing a limit restores the original size");
    }

    #[test]
    fn inspect_waits_for_the_hover_delay_outlines_the_resolved_mark_and_a_click_selects_its_role() {
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, false);
        let mut frame = editor_frames(&ctx, &kit);
        let mark = Use { rect: Rect::from_min_max(Pos2::new(100.0, 100.0), Pos2::new(180.0, 120.0)), radius: 4.0 };
        frame(Vec::new(), None);
        let nodes = frame(Vec::new(), None);
        let button = nodes.iter().find(|(label, _)| label == INSPECT).map(|(_, at)| *at).expect("the Inspect button");
        let click = |at: Pos2| [vec![egui::Event::PointerMoved(at), egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }], vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]];
        for events in click(button) {
            frame(events, None);
        }
        let over = Pos2::new(140.0, 110.0);
        frame(vec![egui::Event::PointerMoved(over)], None);
        assert!(asks(&ctx).1.is_none(), "nothing is asked before the hover delay");
        frame(Vec::new(), None);
        frame(Vec::new(), None);
        frame(Vec::new(), None);
        let ask = asks(&ctx).1.expect("after the delay the mark under the pointer is asked for");
        assert_eq!(ask.at, over);
        let found = Inspected { at: over, found: Some((ColourRole::FocusRing, mark)) };
        frame(Vec::new(), Some(&found));
        let overlay = crate::menu::host::spotted(&ctx);
        assert_eq!(overlay.hover.as_ref().map(|(shown, label)| (shown.rect, label.as_str())), Some((mark.rect, "Focus Ring")), "the resolved mark is outlined and named");
        for events in click(over) {
            frame(events, Some(&found));
        }
        frame(Vec::new(), None);
        assert_eq!(asks(&ctx).0.map(|ask| ask.paints), Some(vec![Paint::Role(ColourRole::FocusRing)]), "the click selects that role");
        assert!(asks(&ctx).1.is_none() && crate::menu::host::spotted(&ctx).hover.is_none(), "and Inspect disarms");
    }

    #[test]
    fn translucent_values_read_and_type_as_hex_plus_opacity() {
        let wash = scene_style::Colour::new(Srgb8::new(0x3a, 0x55, 0xb8), 0.07);
        assert_eq!((hex_of(wash), opacity_of(wash)), ("#3A55B8".to_owned(), "7%".to_owned()));
        assert_eq!(typed_hex("#102030", 0.07), Some(scene_style::Colour::new(Srgb8::new(0x10, 0x20, 0x30), 0.07)), "typing a hex keeps the opacity");
        assert_eq!(typed_opacity("40%", wash), Some(scene_style::Colour::new(wash.srgb, 0.4)));
        assert_eq!(typed_opacity("150", wash), Some(scene_style::Colour::new(wash.srgb, 1.0)), "an opacity above 100% clamps");
        assert_eq!((typed_opacity("most", wash), typed_hex("blue-ish", 1.0)), (None, None));
        assert_eq!((uses_label(1), uses_label(9)), ("1 Use".to_owned(), "9 Uses".to_owned()));
    }
}

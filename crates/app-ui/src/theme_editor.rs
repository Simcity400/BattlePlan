use app_base::chrome_host::{InspectAsk, Inspected, Paint, UsageAsk, Use};
use app_state::app::{App, AppEvent};
use app_state::settings::{Backdrop, Corner, CornerRole, FontRole, Half, Panels, Pattern, Theme, ThemeEditor, ThemeEvent, ThemeHalf};
use egui::{Pos2, Rect, Sense, Vec2};
use scene_style::{ColourRole, Hsv, SpaceRole, Srgb8, TypeRole};
use taffy::prelude::*;

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, Size};
use crate::icons::Icon;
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
pub const CLEAR_NOT_YET: &str = "Not Available Yet";
pub const PATTERN: &str = "Pattern";
pub const PANELS: &str = "Panels";
pub const GLASS: &str = "Glass";
pub const CORNERS: &str = "Corners";
pub const EACH_CORNER: &str = "Each Corner";
pub const FONTS: &str = "Fonts";
pub const FIND_FONT: &str = "Find A Font";
pub const ROUND: &str = "Round";
pub const CHOOSE_A_COLOUR: &str = "Choose A Colour";
pub const HEX: &str = "HEX";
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
    if count == 1 { "1 Use".to_owned() } else { format!("{count} Uses") }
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
    theme.half(half)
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
    let target = next.half_mut(half);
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
    let c = m.kit.c;
    let radius = m.kit.tokens.radius.get(c.chip_radius);
    let (response, ()) = m.hit(id, Look::Bare, Sense::click(), build::fixed(size, size), |m, response| {
        let ring = if response.hovered() || response.has_focus() { c.focus_line } else { c.control_line };
        let edge = Style { size: build::sq(size, size), padding: build::pad(c.control_stroke, c.control_stroke), ..build::column(0.0) };
        let at = m.add(edge, Mark::Plate { fill: None, line: Some((ring, 1.0)), width: c.control_stroke, radius });
        m.inside(at, |m| {
            if colour.is_some_and(|colour| colour.alpha < 1.0) {
                let inset = c.control_stroke;
                let half = f32::midpoint(size - inset - inset - c.control_stroke - c.control_stroke, 0.0);
                for (x, y) in [(0.0, 0.0), (half, 0.0), (0.0, half), (half, half)] {
                    let role = if (x > 0.0) == (y > 0.0) { c.button_band } else { c.divider_line };
                    m.add(Style { position: Position::Absolute, inset: taffy::Rect { left: length(inset + x), right: auto(), top: length(inset + y), bottom: auto() }, size: build::sq(half, half), ..Default::default() }, Mark::Fill { role, radius: 0.0, opacity: 1.0 });
                }
            }
            if let Some(colour) = colour {
                m.add(build::grow(Style::default()), Mark::Swatch { colour: ink_of(colour), radius });
            }
        });
    });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    response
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

fn plane(m: &mut Menu<'_>, id: egui::Id, hsv: &mut Hsv, hue: bool) -> bool {
    let c = m.kit.c;
    let height = if hue { c.builder_hue_height } else { c.builder_picker_plane_height };
    let mut changed = false;
    m.hit(id, Look::Bare, Sense::click_and_drag(), Style { size: taffy::Size { width: auto(), height: length(height) }, ..Default::default() }, |m, response| {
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
            changed = true;
        }
        m.add(Style { size: taffy::Size { width: percent(1.0), height: length(height) }, ..Default::default() }, Mark::Spectrum { hue: (!hue).then_some(hsv.h) });
        let (left, top) = if hue { (hsv.h * rect.width(), f32::midpoint(height, 0.0)) } else { (hsv.s * rect.width(), (1.0 - hsv.v) * height) };
        knob(m, left, top);
    });
    changed
}

fn picker_id(pick: Pick) -> egui::Id {
    egui::Id::new(("theme editor picker", pick))
}

fn picker(m: &mut Menu<'_>, pick: Pick, colour: Option<scene_style::Colour>) -> Option<scene_style::Colour> {
    let c = m.kit.c;
    let id = picker_id(pick);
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
            m.boxed(build::grow(build::column(c.popover_compact_pad)), |m| {
                m.text(HEX, c.group_font, c.quiet_ink);
                let hex_id = id.with("hex");
                let shown = hex_of(base);
                let mut draft = crate::popovers::drafted(&ctx, hex_id, shown.clone());
                let response = m.field(hex_id, &mut draft, HEX, "", None);
                crate::popovers::keep(&ctx, hex_id, &draft);
                if response.lost_focus() && draft.trim() != shown {
                    chosen = typed_hex(&draft, base.alpha);
                }
            });
            m.boxed(build::grow(build::column(c.popover_compact_pad)), |m| {
                m.text(RGB, c.group_font, c.quiet_ink);
                let shown = format!("{}, {}, {}", base.srgb.r, base.srgb.g, base.srgb.b);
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
            if m.ghost(key.with("reset"), Icon::Undo, &format!("{BACK_TO_DERIVED}: {label}"), false, c.popover_action_size, c.popover_small_icon_size).clicked() {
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
    let full = m.prev_scroll(clip).map_or(c.builder_picker_plane_height + c.builder_hue_height + c.field_height + c.button_small_height, |(_, content, _)| content);
    let mut chosen = None;
    m.scroll(clip, full * shown, |m| chosen = picker(m, field.pick, colour));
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
        m.filler();
        m.row(gap, add);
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

fn slider(m: &mut Menu<'_>, id: egui::Id, label: &str, value: f32, range: std::ops::RangeInclusive<f32>, readout: &str) -> Option<f32> {
    let c = m.kit.c;
    let mut moved = f64::from(value);
    let response = m.slider(id, &mut moved, f64::from(*range.start())..=f64::from(*range.end()), 1.0, c.settings_slider_width - c.builder_pad_x, label);
    crate::settings_page::readout(m, readout);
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
    let radius = m.kit.tokens.radius.get(c.chip_radius);
    let edge = Style { padding: build::pad(c.control_stroke, c.control_stroke), ..build::column(0.0) };
    let at = m.add(edge, Mark::Plate { fill: None, line: Some((c.divider_line, 1.0)), width: c.control_stroke, radius });
    m.inside(at, |m| {
        m.boxed(Style { size: taffy::Size { width: auto(), height: length(c.builder_chip_height) }, align_items: AlignItems::STRETCH, ..build::row(0.0) }, |m| {
            for colour in colours {
                m.add(build::grow(Style::default()), Mark::Swatch { colour: *colour, radius: 0.0 });
            }
        });
    });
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
    let modes = [SIMPLE, ADVANCED];
    if let Some(at) = m.segments_sliding(egui::Id::new("theme editor mode"), &modes, usize::from(state.advanced), true) {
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
            if let Some(value) = slider(m, egui::Id::new("theme editor contrast"), CONTRAST, f32::from(values.contrast), range, &format!("{}", values.contrast))
                && value.round() as u8 != values.contrast
            {
                let mut next = theme.clone();
                next.half_mut(half).contrast = value.round() as u8;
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
    if let Some(at) = m.segments(egui::Id::new(("theme editor choice", id)), &labels, &[], selected, true)
        && let Some((value, _)) = options.get(at)
        && *value != current
    {
        set(*value);
    }
}

fn style(m: &mut Menu<'_>, state: &mut State, theme: &Theme, installed: Option<&[scene_text::InstalledFamily]>, acts: &mut Vec<Act>) {
    let s = &theme.style;
    heading(m, STYLE, None, |_| {});
    let with = |edit: &dyn Fn(&mut Theme)| {
        let mut next = theme.clone();
        edit(&mut next);
        next
    };
    #[derive(Clone, Copy, PartialEq)]
    enum Ground {
        Ambient,
        Solid,
        Image,
        Clear,
    }
    let backdrop = match s.backdrop {
        Backdrop::Ambient => Ground::Ambient,
        Backdrop::Solid => Ground::Solid,
        Backdrop::Image(_) => Ground::Image,
        Backdrop::Clear => Ground::Clear,
    };
    above(m, BACKDROP, |m| {
        let kinds = [Ground::Ambient, Ground::Solid, Ground::Image, Ground::Clear];
        let tips = ["", "", "", CLEAR_NOT_YET];
        let picked = m.segments_held(egui::Id::new(("theme editor choice", BACKDROP)), &["Ambient", "Solid", "Image", "Clear"], &tips, kinds.iter().position(|kind| *kind == backdrop), true, &[kinds.len() - 1]);
        match picked.map(|at| kinds[at]).filter(|kind| *kind != backdrop) {
            Some(Ground::Ambient) => edit(acts, with(&|t| t.style.backdrop = Backdrop::Ambient)),
            Some(Ground::Solid) => edit(acts, with(&|t| t.style.backdrop = Backdrop::Solid)),
            Some(Ground::Image) => acts.push(Act::PickImage),
            Some(Ground::Clear) | None => {}
        }
    });
    above(m, PATTERN, |m| {
        choice(m, PATTERN, s.pattern, &[(Pattern::None, "None"), (Pattern::Grid, "Grid"), (Pattern::Grain, "Grain"), (Pattern::Contours, "Contours"), (Pattern::Scanlines, "Scan")], |pattern| edit(acts, with(&|t| t.style.pattern = pattern)));
    });
    above(m, PANELS, |m| {
        choice(m, PANELS, s.panels, &[(Panels::Glass, "Glass"), (Panels::Flat, "Flat"), (Panels::Outlined, "Outlined")], |panels| edit(acts, with(&|t| t.style.panels = panels)));
    });
    labelled(m, GLASS, |m| {
        let range = f32::from(*app_state::look::GLASS.start())..=f32::from(*app_state::look::GLASS.end());
        if let Some(value) = slider(m, egui::Id::new("theme editor glass"), GLASS, f32::from(s.glass), range, &format!("{}%", s.glass))
            && value.round() as u8 != s.glass
        {
            edit(acts, with(&|t| t.style.glass = value.round() as u8));
        }
    });
    corners(m, state, theme, acts);
    fonts(m, theme, installed, acts);
}

fn corners(m: &mut Menu<'_>, state: &mut State, theme: &Theme, acts: &mut Vec<Act>) {
    let corners = theme.style.corners;
    let mut flip = false;
    heading(m, CORNERS, None, |m| {
        let c = m.kit.c;
        let (response, ()) = m.hit(egui::Id::new("theme editor each corner"), Look::Button(Kind::Quiet), Sense::click(), build::centred(Style { size: taffy::Size { width: auto(), height: length(c.button_small_height) }, padding: build::pad(c.button_small_pad_x, 0.0), ..build::row(c.edit_button_gap) }), |m, _| {
            m.text(EACH_CORNER, c.button_font, c.quiet_ink);
            m.icon(if state.each_corner { Icon::ChevronUp } else { Icon::ChevronDown }, c.popover_small_icon_size, c.quiet_ink, false);
        });
        response.widget_info(|| {
            let mut info = egui::WidgetInfo::labeled(egui::WidgetType::Button, true, EACH_CORNER);
            info.selected = Some(state.each_corner);
            info
        });
        flip = response.clicked();
    });
    if flip {
        state.each_corner = !state.each_corner;
    }
    labelled(m, CORNERS, |m| {
        let range = f32::from(*app_state::look::CORNER_SCALE.start())..=f32::from(*app_state::look::CORNER_SCALE.end());
        if let Some(value) = slider(m, egui::Id::new("theme editor corners"), CORNERS, f32::from(corners.scale), range, &format!("{}%", corners.scale))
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
            let readout = match now {
                Corner::Points(points) => format!("{points} px"),
                Corner::Round => ROUND.to_owned(),
            };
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
    let marks = build::Marks { rules: if options.len() > bundled { &rules } else { &[] }, warn: &[], find: Some(FIND_FONT) };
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
            let (response, ()) = m.hit(tab_key(tab), Look::Bare, Sense::click(), Style { size: taffy::Size { width: auto(), height: length(c.builder_tab_height) }, ..build::centred(build::row(0.0)) }, |m, _| {
                m.text(label, if current { TypeRole::BodyStrong } else { TypeRole::Body }, if current { c.overlay_ink } else { c.quiet_ink });
            });
            response.widget_info(|| {
                let mut info = egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label);
                info.selected = Some(current);
                info
            });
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
    let c = m.kit.c;
    let size = c.popover_action_size;
    let (response, ()) = m.hit(id, Look::Nav { current: pressed }, Sense::click(), build::centred(build::fixed(size, size)), |m, response| {
        m.icon(icon, c.popover_small_icon_size, if pressed || response.hovered() { c.overlay_ink } else { c.overlay_quiet_ink }, false);
    });
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label);
        info.selected = Some(pressed);
        info
    });
    let kit = m.kit.clone();
    kit_ui::on_hover_tooltip(response, &kit, label, false)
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
    let panel_rect = Rect::from_min_size(at, Vec2::new(width, shown_height));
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
    let shape = crate::menu::Surface { id: id(), label: title, order: egui::Order::Foreground, padding: Vec2::ZERO, width: Some(width), min_width: width, max_height: Some(most), interactable: true, scrim: false, radius: Some(c.overlay_radius), elevation: Some(c.modal_elevation) };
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
                let minimise = m.ghost(id().with("minimise"), if state.minimised { Icon::ChevronDown } else { Icon::Minus }, fold, false, c.popover_action_size, c.popover_small_icon_size);
                buttons.push(minimise.rect);
                if minimise.clicked() {
                    state.minimised = !state.minimised;
                }
                let close = m.ghost(id().with("close"), Icon::Close, CLOSE, false, c.popover_action_size, c.popover_small_icon_size);
                buttons.push(close.rect);
                if close.clicked() {
                    acts.push(Act::app(AppEvent::Theme(ThemeEvent::Cancel)));
                }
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
                crate::settings_page::choice(m, egui::Id::new(("theme editor choice", "half")), half, &[(Half::Light, "Light"), (Half::Dark, "Dark")], |picked| acts.push(Act::app(AppEvent::Theme(ThemeEvent::Half(picked)))));
            });
            m.boxed(Style { padding: build::pad(c.builder_pad_x, 0.0), flex_shrink: 0.0, ..build::column(0.0) }, |m| tabs(m, &mut state));
            let body_most = (most - c.builder_header_height - c.builder_header_height - c.builder_header_height - c.builder_tab_height).max(0.0);
            m.scroll(id().with("body"), body_most, |m| {
                m.boxed(Style { padding: taffy::Rect { left: length(c.builder_pad_x), right: length(c.builder_pad_x), top: length(0.0), bottom: length(c.builder_section_gap) }, ..build::column(xs) }, |m| match state.tab {
                    Tab::Colours => colours(m, &mut state, (theme, half, refusal), acts),
                    Tab::Style => style(m, &mut state, theme, seen.fonts, acts),
                });
            });
            hairline(m);
            let foot = Style { size: taffy::Size { width: auto(), height: length(c.builder_header_height) }, padding: build::pad(c.builder_pad_x, 0.0), justify_content: JustifyContent::FLEX_END, flex_shrink: 0.0, ..build::row(c.button_gap) };
            m.boxed(foot, |m| {
                if m.button_as(id().with("cancel"), Kind::Secondary, Size::Small, None, CANCEL, true).clicked() {
                    acts.push(Act::app(AppEvent::Theme(ThemeEvent::Cancel)));
                }
                let save = if base.is_some() { SAVE_CHANGES } else { CREATE_THEME };
                if m.button_as(id().with("save"), Kind::Primary, Size::Small, None, save, true).clicked() {
                    acts.push(Act::app(AppEvent::Theme(ThemeEvent::Save)));
                }
            });
            let grip = c.popover_action_size;
            let corner = Style { position: Position::Absolute, inset: taffy::Rect { left: auto(), right: length(0.0), top: auto(), bottom: length(0.0) }, size: build::sq(grip, grip), ..Default::default() };
            let (resize, ()) = m.hit(id().with("resize"), Look::Bare, Sense::drag(), corner, |_, _| {});
            if resize.hovered() || resize.dragged() {
                resize.ctx.set_cursor_icon(egui::CursorIcon::ResizeNwSe);
            }
            if resize.dragged() {
                state.size = Some(Vec2::new(width, shown_height) + resize.drag_delta());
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
        let half = theme.half(Half::Dark);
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

    #[test]
    fn inspect_waits_for_the_hover_delay_outlines_the_resolved_mark_and_a_click_selects_its_role() {
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, false);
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
            grid: app_state::layout::GridMetrics { row: 16.0, gap: 8.0 },
        });
        let mut draft = app_state::look::built_in_theme(app_state::look::reference());
        draft.id = "theme-1".to_owned();
        assert!(app.step(AppEvent::Theme(ThemeEvent::Begin { base: None, draft, half: Half::Dark })).applied());
        let refused = DraftRefused::default();
        let mark = Use { rect: Rect::from_min_max(Pos2::new(100.0, 100.0), Pos2::new(180.0, 120.0)), radius: 4.0 };
        let mut time = 0.0;
        let mut frame = |events: Vec<egui::Event>, inspected: Option<&Inspected>| {
            time += 0.05;
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1600.0, 1000.0));
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), time: Some(time), events, ..Default::default() }, |ui| {
                let seen = Seen { refused: &refused, fonts: None, uses: &[], inspected };
                panel(ui.ctx(), &kit, &app, &seen, &mut Vec::new());
            });
            out.textures_delta.clear();
            out.platform_output.accesskit_update.map(|update| update.nodes.iter().filter_map(|(_, node)| node.label().zip(node.bounds()).map(|(label, at)| (label.to_owned(), Pos2::new(((at.x0 + at.x1) / 2.0) as f32, ((at.y0 + at.y1) / 2.0) as f32)))).collect::<Vec<_>>()).unwrap_or_default()
        };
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

use app_state::app::{App, AppEvent};
use app_state::settings::{Backdrop, Corner, CornerRole, FontRole, Half, Panels, Pattern, Theme, ThemeEditor, ThemeEvent, ThemeHalf};
use egui::{Pos2, Rect, Sense, Vec2};
use scene_style::{ColourRole, Hsv, SpaceRole, Srgb8, TypeRole};
use taffy::prelude::*;

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, Size};
use crate::icons::Icon;
use crate::menu::{Kind as Mark, Look, Menu, build};
use crate::settings_page::DraftRefused;

pub const EDIT_THEME: &str = "Edit Theme";
pub const CREATE_THEME: &str = "Create Theme";
pub const SAVE_CHANGES: &str = "Save Changes";
pub const CANCEL: &str = "Cancel";
pub const SELECT_A_COLOUR: &str = "Select a colour below";
pub const INSPECT: &str = "Inspect";
pub const MINIMISE: &str = "Minimise";
pub const RESTORE: &str = "Restore";
pub const CLOSE: &str = "Close";
pub const NAME: &str = "Name";
pub const APPEARANCE: &str = "Appearance";
pub const COLOURS: &str = "Colours";
pub const TWO_COLOURS: &str = "Two colours, rest derived";
pub const ADVANCED: &str = "Advanced";
pub const FILTER: &str = "Filter colours";
pub const BACKGROUND: &str = "Background";
pub const ACCENT: &str = "Accent";
pub const GLOW: &str = "Glow";
pub const CONTRAST: &str = "Contrast";
pub const DERIVED: &str = "Derived";
pub const CHART_COLOURS: &str = "Chart Colours";
pub const MORE_SERIES: &str = "More";
pub const FEWER_SERIES: &str = "Fewer";
pub const COLOUR_BLIND_SAFE: &str = "Every pair stays apart for colour-blind viewers.";
pub const BACK_TO_DERIVED: &str = "Back To Derived";
pub const STYLE: &str = "Style";
pub const BACKDROP: &str = "Backdrop";
pub const CLEAR_NOT_YET: &str = "Clear · Not Available Yet";
pub const PATTERN: &str = "Pattern";
pub const PANELS: &str = "Panels";
pub const GLASS: &str = "Glass";
pub const CORNERS: &str = "Corners";
pub const FONTS: &str = "Fonts";
pub const ROUND: &str = "Round";
pub const CHOOSE_A_COLOUR: &str = "Choose A Colour";
pub const HEX: &str = "HEX";
pub const RGB: &str = "RGB";
pub const CANT_DRAW: &str = "These colours can’t be used yet";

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

#[derive(Clone, Debug, Default)]
struct State {
    at: Option<Pos2>,
    size: Option<Vec2>,
    minimised: bool,
    advanced: bool,
    corners_advanced: bool,
    selected: Option<Pick>,
    inspecting: bool,
    filter: String,
    more_series: bool,
    opened: bool,
    picker: Option<Rect>,
}

fn state_id() -> egui::Id {
    egui::Id::new("theme editor state")
}

fn picker_id(pick: Pick) -> egui::Id {
    egui::Id::new(("theme editor picker", pick))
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

fn same(a: scene_marks::Color, b: scene_marks::Color) -> bool {
    (a.r(), a.g(), a.b()) == (b.r(), b.g(), b.b())
}

fn shape_colours(shape: &egui::Shape, out: &mut Vec<egui::Color32>) {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| shape_colours(shape, out)),
        egui::Shape::Circle(circle) => out.extend([circle.fill, circle.stroke.color]),
        egui::Shape::Ellipse(ellipse) => out.extend([ellipse.fill, ellipse.stroke.color]),
        egui::Shape::LineSegment { stroke, .. } => out.push(stroke.color),
        egui::Shape::Path(path) => {
            out.push(path.fill);
            if let egui::epaint::ColorMode::Solid(colour) = path.stroke.color {
                out.push(colour);
            }
        }
        egui::Shape::Rect(rect) => out.extend([rect.fill, rect.stroke.color]),
        egui::Shape::Text(text) => {
            out.push(text.fallback_color);
            out.extend(text.override_text_color);
            out.extend(text.galley.job.sections.iter().map(|section| section.format.color));
        }
        egui::Shape::Mesh(mesh) => out.extend(mesh.vertices.first().map(|vertex| vertex.color)),
        _ => {}
    }
}

fn painted(ctx: &egui::Context, skip: &[egui::LayerId]) -> Vec<(Rect, Vec<scene_marks::Color>)> {
    let mut layers = vec![egui::LayerId::background()];
    layers.extend(ctx.memory(|memory| memory.layer_ids().filter(|layer| *layer != egui::LayerId::background()).collect::<Vec<_>>()));
    ctx.graphics(|graphics| {
        let mut out = Vec::new();
        for list in layers.iter().filter(|layer| !skip.contains(layer)).filter_map(|layer| graphics.get(*layer)) {
            for clipped in list.all_entries() {
                let rect = clipped.shape.visual_bounding_rect().intersect(clipped.clip_rect);
                let mut colours = Vec::new();
                shape_colours(&clipped.shape, &mut colours);
                let colours: Vec<scene_marks::Color> = colours.into_iter().filter(|colour| colour.a() > 0).map(|colour| scene_marks::Color::rgba(colour.r(), colour.g(), colour.b(), colour.a())).collect();
                if rect.is_positive() && !colours.is_empty() {
                    out.push((rect, colours));
                }
            }
        }
        out
    })
}

pub fn uses(inks: &[(Rect, Vec<scene_marks::Color>)], colour: scene_marks::Color, skip: &[Rect]) -> Vec<Rect> {
    let mut found: Vec<Rect> = inks.iter().filter(|(rect, colours)| !skip.iter().any(|own| own.contains_rect(*rect)) && colours.iter().any(|held| same(*held, colour))).map(|(rect, _)| *rect).collect();
    found.sort_by(|a, b| b.area().total_cmp(&a.area()));
    let mut outer: Vec<Rect> = Vec::with_capacity(found.len());
    for rect in found {
        if !outer.iter().any(|kept| kept.expand(1.0).contains_rect(rect)) {
            outer.push(rect);
        }
    }
    outer
}

pub fn role_at(kit: &Kit, inks: &[(Rect, Vec<scene_marks::Color>)], at: Pos2, skip: &[Rect]) -> Option<(ColourRole, Rect)> {
    let roles: Vec<(ColourRole, scene_marks::Color)> = ColourRole::ALL.into_iter().map(|role| (role, ink_of(kit.tokens.colour(role)))).collect();
    inks.iter()
        .rev()
        .filter(|(rect, _)| rect.contains(at) && !skip.iter().any(|own| own.contains(at)))
        .find_map(|(rect, colours)| colours.iter().find_map(|colour| roles.iter().find(|(_, ink)| same(*ink, *colour)).map(|(role, _)| (*role, *rect))))
}

fn swatch(m: &mut Menu<'_>, id: egui::Id, size: f32, colour: Option<scene_style::Colour>, label: &str) -> egui::Response {
    let c = m.kit.c;
    let round = f32::midpoint(size, 0.0);
    let (response, ()) = m.hit(id, Look::Bare, Sense::click(), build::fixed(size, size), |m, response| {
        let ring = if response.hovered() || response.has_focus() { c.focus_line } else { c.control_line };
        let edge = Style { size: build::sq(size, size), padding: build::pad(c.control_stroke, c.control_stroke), ..build::column(0.0) };
        let at = m.add(edge, Mark::Plate { fill: None, line: Some((ring, 1.0)), width: c.control_stroke, radius: round });
        if let Some(colour) = colour {
            m.inside(at, |m| m.add(build::grow(Style::default()), Mark::Swatch { colour: ink_of(colour), radius: round }));
        }
    });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    response
}

fn hex_field(m: &mut Menu<'_>, id: egui::Id, label: &str, colour: Option<scene_style::Colour>) -> Option<scene_style::Colour> {
    let shown = colour.map(app_state::look::colour_text).unwrap_or_default();
    let ctx = m.ctx();
    let mut draft = crate::popovers::drafted(&ctx, id, shown.clone());
    let width = m.kit.c.builder_hex_width;
    let response = m.boxed(Style { size: taffy::Size { width: length(width), height: auto() }, ..build::row(0.0) }, |m| m.field(id, &mut draft, label, "", None));
    crate::popovers::keep(&ctx, id, &draft);
    (response.lost_focus() && draft.trim() != shown).then(|| app_state::look::parse_colour(&draft).ok()).flatten()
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

fn beside(ctx: &egui::Context, kit: &Kit, panel: Rect, row: Rect) -> kit_ui::AnchorRect {
    let c = &kit.c;
    let width = c.builder_picker_width;
    let gap = c.popover_gap;
    let screen = ctx.content_rect();
    let left = if panel.left() - gap - width >= screen.left() + c.popover_edge { panel.left() - gap - width } else { panel.right() + gap };
    kit_ui::AnchorRect::of(Rect::from_min_max(Pos2::new(left, row.top()), Pos2::new(left + width, row.top())))
}

fn picker(ctx: &egui::Context, kit: &Kit, pick: Pick, anchor: kit_ui::AnchorRect, colour: Option<scene_style::Colour>) -> (Option<scene_style::Colour>, Option<Rect>) {
    let id = picker_id(pick);
    if !kit_ui::popover_is_open(ctx, id) {
        return (None, None);
    }
    let base = colour.unwrap_or(scene_style::Colour::opaque(Srgb8::new(0, 0, 0)));
    let hsv_key = id.with("hsv");
    let mut hsv = ctx.data(|data| data.get_temp::<(Srgb8, Hsv)>(hsv_key)).filter(|(held, _)| *held == base.srgb).map_or_else(|| Hsv::of(base.srgb), |(_, hsv)| hsv);
    let mut chosen = None;
    let label = pick.label();
    let config = kit_ui::PopoverConfig::new(id, anchor, &label).align(kit_ui::PopoverAlign::Start).width(kit.c.builder_picker_width).opener(kit_ui::popover_opener(ctx, id));
    let out = crate::menu::popover(ctx, kit, config, |m| {
        let c = m.kit.c;
        let gap = m.kit.space(SpaceRole::Sm);
        m.boxed(Style { padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), ..build::column(gap) }, |m| {
            m.row(gap, |m| {
                m.boxed(build::grow(build::column(0.0)), |m| {
                    m.label(&label, TypeRole::BodyStrong, c.overlay_ink, false);
                    m.label(CHOOSE_A_COLOUR, TypeRole::Label, c.quiet_ink, false);
                });
                swatch(m, id.with("swatch"), c.builder_series_swatch_size, Some(base), &label);
            });
            let moved = plane(m, id.with("plane"), &mut hsv, false) | plane(m, id.with("hue"), &mut hsv, true);
            if moved {
                chosen = Some(scene_style::Colour::new(hsv.srgb(), base.alpha));
            }
            m.row(gap, |m| {
                m.boxed(build::grow(build::column(c.popover_compact_pad)), |m| {
                    m.text(HEX, c.group_font, c.quiet_ink);
                    if let Some(typed) = hex_field(m, id.with("hex"), HEX, Some(base)) {
                        chosen = Some(typed);
                    }
                });
                m.boxed(build::grow(build::column(c.popover_compact_pad)), |m| {
                    m.text(RGB, c.group_font, c.quiet_ink);
                    let shown = format!("{}, {}, {}", base.srgb.r, base.srgb.g, base.srgb.b);
                    let rgb_id = id.with("rgb");
                    let ctx = m.ctx();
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
    });
    if out.closed {
        kit_ui::popover_close(ctx, id, true);
    }
    let next = chosen.map_or(base.srgb, |colour| colour.srgb);
    ctx.data_mut(|data| data.insert_temp(hsv_key, (next, hsv)));
    (chosen, Some(out.rect))
}

struct Field<'a> {
    pick: Pick,
    badge: Option<(String, ColourRole)>,
    resettable: bool,
    usage: &'a str,
}

struct Place {
    panel: Rect,
    picker: Option<Rect>,
}

fn colour_row(m: &mut Menu<'_>, state: &mut State, place: &mut Place, field: &Field<'_>, (theme, half): (&Theme, Half), acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let values = half_of(theme, half);
    let colour = current(&m.kit, values, field.pick);
    let selected = state.selected == Some(field.pick);
    let radius = m.kit.tokens.radius.get(c.control_radius);
    let kind = if selected { Mark::Plate { fill: Some((c.row_selected_band, 1.0)), line: Some((c.focus_line, 1.0)), width: c.control_stroke, radius } } else { Mark::Box };
    let gap = m.kit.space(SpaceRole::Sm);
    let key = egui::Id::new(("theme editor row", field.pick));
    let at = m.keyed(key, Style { size: taffy::Size { width: auto(), height: length(c.builder_row_height) }, padding: build::pad(m.kit.space(SpaceRole::Xs), 0.0), ..build::row(gap) }, kind);
    let row = m.prev_rect(key).unwrap_or(Rect::NOTHING);
    m.inside(at, |m| {
        let label = field.pick.label();
        let (name, ()) = m.hit(key.with("name"), Look::Bare, Sense::click(), build::grow(build::row(0.0)), |m, _| {
            m.label(&label, TypeRole::Body, if selected { c.overlay_ink } else { c.quiet_ink }, false);
        });
        name.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label.as_str()));
        let name = if field.usage.is_empty() { name } else { kit_ui::on_hover_tooltip(name, &m.kit, field.usage, true) };
        if name.clicked() {
            state.selected = if selected { None } else { Some(field.pick) };
        }
        if let Some((badge, ink)) = &field.badge {
            m.text(badge, TypeRole::Data, *ink);
        }
        if field.resettable && input_text(values, field.pick).is_some() {
            let reset = m.ghost(key.with("reset"), Icon::Undo, &format!("{BACK_TO_DERIVED}: {label}"), false, c.popover_action_size, c.popover_small_icon_size);
            if reset.clicked() {
                edit(acts, with_colour(theme, half, field.pick, None));
            }
        }
        let opened = swatch(m, key.with("swatch"), c.builder_swatch_size, colour, &format!("{CHOOSE_A_COLOUR}: {label}"));
        let ctx = m.ctx();
        if opened.clicked() {
            state.selected = Some(field.pick);
            kit_ui::popover_toggle(&ctx, picker_id(field.pick), Some(opened.id));
        }
        let (chosen, shown) = picker(&ctx, &m.kit, field.pick, beside(&ctx, &m.kit, place.panel, row), colour);
        if let Some(chosen) = chosen {
            edit(acts, with_colour(theme, half, field.pick, Some(chosen)));
        }
        place.picker = place.picker.or(shown);
        if let Some(typed) = hex_field(m, egui::Id::new(("theme editor hex", field.pick, half)), &format!("{label} {HEX}"), colour) {
            edit(acts, with_colour(theme, half, field.pick, Some(typed)));
        }
    });
}

fn hairline(m: &mut Menu<'_>) {
    let c = m.kit.c;
    m.add(Style { size: taffy::Size { width: auto(), height: length(c.control_stroke) }, flex_shrink: 0.0, ..Default::default() }, Mark::Fill { role: c.divider_line, radius: 0.0, opacity: 1.0 });
}

fn heading(m: &mut Menu<'_>, title: &str, detail: Option<&str>, trailing: impl FnOnce(&mut Menu<'_>)) {
    let c = m.kit.c;
    m.space(c.builder_section_gap);
    hairline(m);
    m.space(m.kit.space(SpaceRole::Sm));
    let gap = m.kit.space(SpaceRole::Sm);
    m.row(gap, |m| {
        m.boxed(build::grow(build::column(0.0)), |m| {
            m.label(title, TypeRole::BodyStrong, c.overlay_ink, false);
            if let Some(detail) = detail {
                m.label(detail, TypeRole::Label, c.quiet_ink, false);
            }
        });
        m.row(gap, trailing);
    });
    m.space(m.kit.space(SpaceRole::Xs));
}

fn labelled(m: &mut Menu<'_>, label: &str, add: impl FnOnce(&mut Menu<'_>)) {
    lined(m, label, FlexWrap::NoWrap, add);
}

fn wrapping(m: &mut Menu<'_>, label: &str, add: impl FnOnce(&mut Menu<'_>)) {
    lined(m, label, FlexWrap::Wrap, add);
}

fn lined(m: &mut Menu<'_>, label: &str, wrap: FlexWrap, add: impl FnOnce(&mut Menu<'_>)) {
    let c = m.kit.c;
    let gap = m.kit.space(SpaceRole::Sm);
    let style = Style { min_size: taffy::Size { width: auto(), height: length(c.builder_row_height) }, flex_wrap: wrap, gap: taffy::Size { width: length(gap), height: length(m.kit.space(SpaceRole::Xs)) }, ..build::row(gap) };
    m.boxed(style, |m| {
        m.boxed(Style { size: taffy::Size { width: length(c.builder_label_width), height: auto() }, ..build::row(0.0) }, |m| m.label(label, TypeRole::Body, c.quiet_ink, false));
        m.filler();
        m.row(gap, add);
    });
}

fn slider(m: &mut Menu<'_>, id: egui::Id, label: &str, value: f32, range: std::ops::RangeInclusive<f32>, readout: &str) -> Option<f32> {
    let c = m.kit.c;
    let mut moved = f64::from(value);
    let response = m.slider(id, &mut moved, f64::from(*range.start())..=f64::from(*range.end()), 1.0, c.settings_slider_width, label);
    m.boxed(Style { min_size: taffy::Size { width: length(c.settings_readout_width), height: auto() }, justify_content: JustifyContent::FLEX_END, ..build::row(0.0) }, |m| m.text(readout, TypeRole::Data, c.quiet_ink));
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

fn colours(m: &mut Menu<'_>, state: &mut State, place: &mut Place, (theme, half, refused): (&Theme, Half, Option<&str>), acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let mut advanced = state.advanced;
    heading(m, COLOURS, (!advanced).then_some(TWO_COLOURS), |m| {
        m.switch(egui::Id::new("theme editor advanced"), &mut advanced, ADVANCED);
        m.text(ADVANCED, TypeRole::Body, c.quiet_ink);
    });
    state.advanced = advanced;
    if let Some(why) = refused {
        m.notice(kit_ui::Severity::Error, &format!("{CANT_DRAW}: {why}"), None);
        m.space(m.kit.space(SpaceRole::Xs));
    }
    let row = |m: &mut Menu<'_>, state: &mut State, place: &mut Place, pick: Pick, acts: &mut Vec<Act>, usage: &str| {
        let badge = match pick {
            Pick::Role(role) => contrast_badge(&m.kit, role),
            _ => None,
        };
        let resettable = matches!(pick, Pick::Role(_) | Pick::Series(_));
        colour_row(m, state, place, &Field { pick, badge, resettable, usage }, (theme, half), acts);
    };
    if !state.advanced {
        row(m, state, place, Pick::Background, acts, ColourRole::SurfaceCanvas.usage());
        row(m, state, place, Pick::Accent, acts, ColourRole::Accent.usage());
        row(m, state, place, Pick::Glow, acts, ColourRole::BackdropGlowB.usage());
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
        m.space(m.kit.space(SpaceRole::Xs));
        m.text(DERIVED, c.group_font, c.quiet_ink);
        let derived = [ColourRole::GlassPanelFlat, ColourRole::TextPrimary, ColourRole::TextSecondary, ColourRole::TextTertiary, ColourRole::HairlineStrong, ColourRole::Positive, ColourRole::Negative, ColourRole::Warning];
        let derived = derived.map(|role| ink_of(m.kit.tokens.colour(role)));
        strip(m, &derived);
        let series: Vec<scene_marks::Color> = (0..shown_series()).filter_map(|slot| m.kit.tokens.series.slot(slot)).map(ink_of).collect();
        strip(m, &series);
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
        m.text(group, c.group_font, c.quiet_ink);
        for role in roles {
            row(m, state, place, Pick::Role(role), acts, role.usage());
        }
    }
    if query.is_empty() || CHART_COLOURS.to_lowercase().contains(&query) {
        m.space(m.kit.space(SpaceRole::Sm));
        m.text(CHART_COLOURS, c.group_font, c.quiet_ink);
        let total = m.kit.tokens.series.len();
        let shown = if state.more_series { total } else { shown_series().min(total) };
        for slot in 0..shown {
            row(m, state, place, Pick::Series(slot), acts, "");
        }
        let rest = total.saturating_sub(shown_series());
        let more = if state.more_series { FEWER_SERIES.to_owned() } else { format!("{rest} {MORE_SERIES}") };
        if rest > 0 && m.boxed(Style { align_self: Some(AlignSelf::FLEX_START), ..build::row(0.0) }, |m| m.button_as(egui::Id::new("theme editor more series"), Kind::Secondary, Size::Small, None, &more, true).clicked()) {
            state.more_series = !state.more_series;
        }
        let series_refused = refused.filter(|why| why.contains("series"));
        let gap = m.kit.space(SpaceRole::Xs);
        m.row(gap, |m| match series_refused {
            Some(why) => {
                m.icon(Icon::Alert, c.popover_small_icon_size, c.error_ink, false);
                m.boxed(build::grow(build::column(0.0)), |m| m.wrapped(why, TypeRole::Label, c.error_ink));
            }
            None => {
                m.icon(Icon::Check, c.popover_small_icon_size, c.positive_ink, false);
                m.label(COLOUR_BLIND_SAFE, TypeRole::Label, c.quiet_ink, false);
            }
        });
    }
}

fn choice<T: PartialEq + Copy>(m: &mut Menu<'_>, id: &str, current: T, options: &[(T, &str)], set: impl FnMut(T)) {
    crate::settings_page::choice(m, egui::Id::new(("theme editor choice", id)), current, options, set);
}

fn style(m: &mut Menu<'_>, theme: &Theme, acts: &mut Vec<Act>) {
    let s = &theme.style;
    heading(m, STYLE, None, |_| {});
    let with = |edit: &dyn Fn(&mut Theme)| {
        let mut next = theme.clone();
        edit(&mut next);
        next
    };
    #[derive(Clone, Copy, PartialEq)]
    enum Kindof {
        Ambient,
        Solid,
        Image,
        Clear,
    }
    let backdrop = match s.backdrop {
        Backdrop::Ambient => Kindof::Ambient,
        Backdrop::Solid => Kindof::Solid,
        Backdrop::Image(_) => Kindof::Image,
        Backdrop::Clear => Kindof::Clear,
    };
    wrapping(m, BACKDROP, |m| {
        let kinds = [Kindof::Ambient, Kindof::Solid, Kindof::Image, Kindof::Clear];
        let tips = ["", "", "", CLEAR_NOT_YET];
        let picked = m.segments_held(egui::Id::new(("theme editor choice", BACKDROP)), &["Ambient", "Solid", "Image", "Clear"], &tips, kinds.iter().position(|kind| *kind == backdrop), false, &[kinds.len() - 1]);
        match picked.map(|at| kinds[at]).filter(|kind| *kind != backdrop) {
            Some(Kindof::Ambient) => edit(acts, with(&|t| t.style.backdrop = Backdrop::Ambient)),
            Some(Kindof::Solid) => edit(acts, with(&|t| t.style.backdrop = Backdrop::Solid)),
            Some(Kindof::Image) => acts.push(Act::PickImage),
            Some(Kindof::Clear) | None => {}
        }
    });
    wrapping(m, PATTERN, |m| {
        choice(m, PATTERN, s.pattern, &[(Pattern::None, "None"), (Pattern::Grid, "Grid"), (Pattern::Grain, "Grain"), (Pattern::Contours, "Contours"), (Pattern::Scanlines, "Scan")], |pattern| edit(acts, with(&|t| t.style.pattern = pattern)));
    });
    wrapping(m, PANELS, |m| {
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
}

fn corners(m: &mut Menu<'_>, state: &mut State, theme: &Theme, acts: &mut Vec<Act>) {
    let corners = theme.style.corners;
    let mut advanced = state.corners_advanced;
    let quiet = m.kit.c.quiet_ink;
    heading(m, CORNERS, None, |m| {
        m.switch(egui::Id::new("theme editor corners advanced"), &mut advanced, &format!("{CORNERS} {ADVANCED}"));
        m.text(ADVANCED, TypeRole::Body, quiet);
    });
    state.corners_advanced = advanced;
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
    if !state.corners_advanced {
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

fn families(installed: Option<&[scene_text::InstalledFamily]>) -> Vec<(String, String)> {
    let mut names: Vec<String> = vec![app_state::look::BUNDLED_FONT.to_owned()];
    for face in scene_text::theme_faces() {
        if !names.iter().any(|name| name == face.family) {
            names.push(face.family.to_owned());
        }
    }
    for family in installed.unwrap_or_default() {
        if !names.contains(&family.name) {
            names.push(family.name.clone());
        }
    }
    names.into_iter().map(|name| (name.clone(), name)).collect()
}

fn fonts(m: &mut Menu<'_>, theme: &Theme, installed: Option<&[scene_text::InstalledFamily]>, acts: &mut Vec<Act>) {
    heading(m, FONTS, None, |_| {});
    let options = families(installed);
    let width = m.kit.c.settings_select_width;
    for role in FontRole::ALL {
        labelled(m, role.label(), |m| {
            let now = theme.style.fonts.get(role);
            let current = if now.trim().is_empty() { app_state::look::BUNDLED_FONT.to_owned() } else { now.to_owned() };
            if let Some(family) = m.select(egui::Id::new(("theme editor font", role)), role.label(), &current, &options, width) {
                let mut next = theme.clone();
                next.style.fonts = theme.style.fonts.with(role, &family);
                edit(acts, next);
            }
        });
    }
}

type Inks<'a> = &'a [(Rect, Vec<scene_marks::Color>)];

pub fn panel(ctx: &egui::Context, kit: &Kit, app: &App, (refused, installed, inks): (&DraftRefused, Option<&[scene_text::InstalledFamily]>, Inks<'_>), acts: &mut Vec<Act>) {
    let ThemeEditor::Editing { base, draft, half } = app.theme() else {
        ctx.data_mut(|data| data.remove::<State>(state_id()));
        return;
    };
    let (theme, half) = (draft, *half);
    let c = kit.c;
    let mut state = ctx.data(|data| data.get_temp::<State>(state_id())).unwrap_or_default();
    let screen = ctx.content_rect();
    let width = if state.minimised { c.builder_minimised_width } else { state.size.map_or(c.builder_width, |size| size.x).max(c.builder_min_width) };
    let height = if state.minimised { c.builder_header_height } else { state.size.map_or(screen.height() - c.builder_margin - c.builder_margin, |size| size.y).max(c.builder_min_height) };
    let at = state.at.unwrap_or_else(|| Pos2::new(screen.right() - width - c.builder_margin, screen.top() + c.builder_margin));
    let at = Pos2::new(at.x.clamp(screen.left(), (screen.right() - width).max(screen.left())), at.y.clamp(screen.top(), (screen.bottom() - c.builder_header_height).max(screen.top())));
    let id = egui::Id::new("theme editor");
    let title = if base.is_some() { EDIT_THEME } else { CREATE_THEME };
    let panel_rect = Rect::from_min_size(at, Vec2::new(width, height));
    let skip = [panel_rect, state.picker.unwrap_or(Rect::NOTHING)];
    let refusal = match half {
        Half::Dark => refused.dark.as_deref(),
        Half::Light => refused.light.as_deref(),
    };
    let mut drawn_here = inks.to_vec();
    drawn_here.extend(painted(ctx, &[egui::LayerId::new(egui::Order::Foreground, id), egui::LayerId::new(egui::Order::Foreground, id.with("inspect"))]));
    let inks = drawn_here.as_slice();
    let mut outlines = Vec::new();
    if state.inspecting {
        let pointer = ctx.input(|input| input.pointer.hover_pos());
        let hovered = pointer.and_then(|at| role_at(kit, inks, at, &skip));
        let shield = egui::Area::new(id.with("inspect")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| ui.allocate_response(screen.size(), Sense::click()));
        if let Some((role, rect)) = hovered {
            outlines.push(rect);
            if let Some(at) = pointer {
                kit_ui::text_tooltip(ctx, kit, id.with("inspect tip"), &role_label(role), Rect::from_center_size(at, Vec2::ZERO), true);
            }
        }
        if shield.inner.clicked() {
            if let Some((role, _)) = hovered {
                state.selected = Some(Pick::Role(role));
                state.advanced = true;
                state.filter.clear();
            }
            state.inspecting = false;
        }
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            state.inspecting = false;
        }
    }
    let mut count = None;
    if let Some(pick) = state.selected
        && let Some(colour) = drawn(kit, pick)
    {
        let rects = uses(inks, ink_of(colour), &skip);
        count = Some(rects.len());
        outlines.extend(rects);
    }
    crate::menu::host::outline(ctx, outlines);
    let subtitle = match (state.selected, count) {
        (Some(pick), Some(count)) => format!("{} · {count} {}", pick.label(), if count == 1 { "use" } else { "uses" }),
        (Some(pick), None) => pick.label(),
        _ => SELECT_A_COLOUR.to_owned(),
    };
    let shape = crate::menu::Surface { id, label: title, order: egui::Order::Foreground, padding: Vec2::ZERO, width: Some(width), min_width: width, max_height: Some(height), interactable: true, scrim: false, radius: Some(c.overlay_radius), elevation: Some(c.modal_elevation) };
    let scope = kit_ui::PopoverScope::opened(!state.opened, kit_ui::keyboard_led(ctx));
    state.opened = true;
    let mut place = Place { panel: panel_rect, picker: None };
    let floating = kit.floating();
    crate::menu::surface(ctx, &floating, &shape, scope, 1.0, |_| at, |m| {
        m.boxed(Style { size: taffy::Size { width: auto(), height: length(height) }, ..build::column(0.0) }, |m| {
            let gap = m.kit.space(SpaceRole::Sm);
            let head = Style { size: taffy::Size { width: auto(), height: length(c.builder_header_height) }, padding: build::pad(c.builder_pad_x, 0.0), flex_shrink: 0.0, ..build::row(gap) };
            let (drag, ()) = m.hit(id.with("drag"), Look::Bare, Sense::drag(), head, |m, _| {
                m.text(title, TypeRole::BodyStrong, c.overlay_ink);
                if state.minimised {
                    m.filler();
                } else {
                    m.label(&subtitle, TypeRole::Label, c.quiet_ink, false);
                    let kind = if state.inspecting { Kind::Primary } else { Kind::Quiet };
                    if m.button_as(id.with("inspect button"), kind, Size::Small, Some(Icon::Target), INSPECT, true).clicked() {
                        state.inspecting = !state.inspecting;
                    }
                }
                let fold = if state.minimised { RESTORE } else { MINIMISE };
                if m.ghost(id.with("minimise"), if state.minimised { Icon::ChevronDown } else { Icon::Minus }, fold, false, c.popover_action_size, c.popover_small_icon_size).clicked() {
                    state.minimised = !state.minimised;
                }
                if m.ghost(id.with("close"), Icon::Close, CLOSE, false, c.popover_action_size, c.popover_small_icon_size).clicked() {
                    acts.push(Act::app(AppEvent::Theme(ThemeEvent::Cancel)));
                }
            });
            if drag.dragged() {
                state.at = Some(at + drag.drag_delta());
            }
            if state.minimised {
                return;
            }
            hairline(m);
            let body = (height - c.builder_header_height - c.builder_header_height - c.control_stroke - c.control_stroke).max(0.0);
            m.scroll(id.with("body"), body, |m| {
                let xs = m.kit.space(SpaceRole::Xs);
                m.boxed(Style { padding: build::pad(c.builder_pad_x, c.builder_section_gap), ..build::column(xs) }, |m| {
                    m.text(NAME, c.group_font, c.quiet_ink);
                    let name_id = id.with("name");
                    let ctx = m.ctx();
                    let mut name = crate::popovers::drafted(&ctx, name_id, theme.name.clone());
                    let response = m.field(name_id, &mut name, NAME, "", None);
                    crate::popovers::keep(&ctx, name_id, &name);
                    if response.lost_focus() && name != theme.name {
                        let mut next = theme.clone();
                        next.name = name;
                        edit(acts, next);
                    }
                    labelled(m, APPEARANCE, |m| choice(m, APPEARANCE, half, &[(Half::Light, "Light"), (Half::Dark, "Dark")], |picked| acts.push(Act::app(AppEvent::Theme(ThemeEvent::Half(picked))))));
                    colours(m, &mut state, &mut place, (theme, half, refusal), acts);
                    style(m, theme, acts);
                    corners(m, &mut state, theme, acts);
                    fonts(m, theme, installed, acts);
                });
            });
            hairline(m);
            let foot = Style { size: taffy::Size { width: auto(), height: length(c.builder_header_height) }, padding: build::pad(c.builder_pad_x, 0.0), justify_content: JustifyContent::FLEX_END, flex_shrink: 0.0, ..build::row(c.button_gap) };
            m.boxed(foot, |m| {
                if m.button_as(id.with("cancel"), Kind::Secondary, Size::Small, None, CANCEL, true).clicked() {
                    acts.push(Act::app(AppEvent::Theme(ThemeEvent::Cancel)));
                }
                let save = if base.is_some() { SAVE_CHANGES } else { CREATE_THEME };
                if m.button_as(id.with("save"), Kind::Primary, Size::Small, None, save, true).clicked() {
                    acts.push(Act::app(AppEvent::Theme(ThemeEvent::Save)));
                }
            });
            let grip = c.popover_action_size;
            let corner = Style { position: Position::Absolute, inset: taffy::Rect { left: auto(), right: length(0.0), top: auto(), bottom: length(0.0) }, size: build::sq(grip, grip), ..Default::default() };
            let (resize, ()) = m.hit(id.with("resize"), Look::Bare, Sense::drag(), corner, |_, _| {});
            if resize.hovered() || resize.dragged() {
                resize.ctx.set_cursor_icon(egui::CursorIcon::ResizeNwSe);
            }
            if resize.dragged() {
                state.size = Some(Vec2::new(width, height) + resize.drag_delta());
            }
        });
    });
    state.picker = place.picker;
    ctx.data_mut(|data| data.insert_temp(state_id(), state));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_and_inspect_read_mark_drawn_surfaces_and_skip_the_builder_itself() {
        let settings = app_state::settings::Settings::default();
        let styled = crate::style::styled(&crate::style::theme(&settings, scene_style::Mode::Dark).unwrap(), 1.0).unwrap();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let accent = ink_of(kit.tokens.colour(ColourRole::Accent));
        let faint = accent.with_alpha(0.4);
        let sidebar = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(200.0, 600.0));
        let chip = Rect::from_min_max(Pos2::new(20.0, 40.0), Pos2::new(120.0, 64.0));
        let own = Rect::from_min_max(Pos2::new(800.0, 20.0), Pos2::new(1100.0, 700.0));
        let inside = Rect::from_min_max(Pos2::new(820.0, 60.0), Pos2::new(900.0, 80.0));
        let inks = vec![(sidebar, vec![ink_of(kit.tokens.colour(ColourRole::GlassChromeFlat))]), (chip, vec![faint]), (inside, vec![accent])];
        assert_eq!(uses(&inks, accent, &[own]), vec![chip], "a faded accent on the sidebar is a use; the builder's own swatch is not");
        let (role, rect) = role_at(&kit, &inks, Pos2::new(50.0, 50.0), &[own]).expect("Inspect finds the topmost mark under the pointer");
        assert!(same(ink_of(kit.tokens.colour(role)), accent) && rect == chip, "{role:?} {rect:?}");
        assert_eq!(role_at(&kit, &inks, Pos2::new(850.0, 70.0), &[own]), None, "Inspect ignores the builder itself");
    }
}

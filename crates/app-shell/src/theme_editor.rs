use app_state::app::{App, AppEvent};
use app_state::settings::{Backdrop, Corner, CornerRole, FontRole, Half, Panels, Pattern, Theme, ThemeEditor, ThemeEvent, ThemeHalf};
use egui::{Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use scene_style::{ColourRole, Hsv, SpaceRole, Srgb8, TypeRole};

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, Size};
use crate::icons::Icon;
use crate::settings_page::{self as page, DraftRefused};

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
pub const PATTERN: &str = "Pattern";
pub const PANELS: &str = "Panels";
pub const GLASS: &str = "Glass";
pub const CORNERS: &str = "Corners";
pub const FONTS: &str = "Fonts";
pub const ROUND: &str = "Round";
pub const CHOOSE_A_COLOUR: &str = "Choose a colour";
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

fn paint(colour: scene_style::Colour) -> Color32 {
    crate::style::paint(colour)
}

fn shape_colours(shape: &egui::Shape, out: &mut Vec<Color32>) {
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

fn painted(ctx: &egui::Context, skip: &[egui::LayerId]) -> Vec<(Rect, Vec<Color32>)> {
    let mut layers = vec![egui::LayerId::background()];
    layers.extend(ctx.memory(|memory| memory.layer_ids().collect::<Vec<_>>()));
    ctx.graphics(|graphics| {
        let mut out = Vec::new();
        for layer in layers.iter().filter(|layer| !skip.contains(layer)) {
            let Some(list) = graphics.get(*layer) else { continue };
            for clipped in list.all_entries() {
                let rect = clipped.shape.visual_bounding_rect().intersect(clipped.clip_rect);
                if !rect.is_positive() {
                    continue;
                }
                let mut colours = Vec::new();
                shape_colours(&clipped.shape, &mut colours);
                colours.retain(|colour| *colour != Color32::TRANSPARENT);
                if !colours.is_empty() {
                    out.push((rect, colours));
                }
            }
        }
        out
    })
}

fn uses(ctx: &egui::Context, colour: Color32, skip: &[egui::LayerId]) -> Vec<Rect> {
    painted(ctx, skip).into_iter().filter(|(_, colours)| colours.contains(&colour)).map(|(rect, _)| rect).collect()
}

fn role_at(ctx: &egui::Context, kit: &Kit, at: Pos2, skip: &[egui::LayerId]) -> Option<(ColourRole, Rect)> {
    let roles: Vec<(ColourRole, Color32)> = ColourRole::ALL.into_iter().map(|role| (role, kit.ink(role))).collect();
    painted(ctx, skip).into_iter().rev().filter(|(rect, _)| rect.contains(at)).find_map(|(rect, colours)| colours.iter().find_map(|colour| roles.iter().find(|(_, ink)| ink == colour).map(|(role, _)| (*role, rect))))
}

fn swatch(ui: &mut Ui, kit: &Kit, size: f32, colour: Option<Color32>, label: &str) -> egui::Response {
    let c = &kit.c;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let centre = rect.center();
    let radius = f32::midpoint(size, 0.0);
    if let Some(colour) = colour {
        ui.painter().circle_filled(centre, radius, colour);
    }
    let ring = if response.hovered() || response.has_focus() { c.focus_line } else { c.control_line };
    ui.painter().circle_stroke(centre, radius, Stroke::new(c.control_stroke, kit.ink(ring)));
    response
}

fn hex_field(ui: &mut Ui, kit: &Kit, id: egui::Id, label: &str, colour: Option<scene_style::Colour>) -> Option<scene_style::Colour> {
    let shown = colour.map(app_state::look::colour_text).unwrap_or_default();
    let mut draft = crate::arrange::drafted(ui, id, shown.clone());
    let response = ui.scope(|ui| {
        ui.set_width(kit.c.builder_hex_width);
        kit_ui::field(ui, kit, &mut draft, label, id)
    });
    crate::arrange::keep(ui, id, &draft);
    let response = response.inner;
    (response.lost_focus() && draft.trim() != shown).then(|| app_state::look::parse_colour(&draft).ok()).flatten()
}

fn sv_plane(ui: &mut Ui, kit: &Kit, hsv: &mut Hsv) -> bool {
    let c = &kit.c;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), c.builder_picker_plane_height), Sense::click_and_drag());
    let steps = c.builder_picker_steps_count.max(1);
    let mut mesh = egui::Mesh::default();
    let colour = |s: f32, v: f32| {
        let Srgb8 { r, g, b } = Hsv { h: hsv.h, s, v }.srgb();
        Color32::from_rgb(r, g, b)
    };
    for row in 0..=steps {
        for column in 0..=steps {
            let (s, v) = (column as f32 / steps as f32, 1.0 - row as f32 / steps as f32);
            mesh.colored_vertex(Pos2::new(rect.left() + s * rect.width(), rect.top() + (1.0 - v) * rect.height()), colour(s, v));
        }
    }
    let width = steps + 1;
    for row in 0..steps {
        for column in 0..steps {
            let at = row * width + column;
            mesh.add_triangle(at, at + 1, at + width);
            mesh.add_triangle(at + 1, at + width + 1, at + width);
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
    ui.painter().rect_stroke(rect, kit.radius(c.control_radius), Stroke::new(c.control_stroke, kit.ink(c.divider_line)), StrokeKind::Inside);
    let mut changed = false;
    if let Some(at) = response.interact_pointer_pos() {
        hsv.s = ((at.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        hsv.v = 1.0 - ((at.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
        changed = response.dragged() || response.clicked();
    }
    let knob = Pos2::new(rect.left() + hsv.s * rect.width(), rect.top() + (1.0 - hsv.v) * rect.height());
    ui.painter().circle_stroke(knob, f32::midpoint(c.builder_picker_knob_size, 0.0), Stroke::new(c.focus_stroke, kit.ink(c.overlay_ink)));
    changed
}

fn hue_strip(ui: &mut Ui, kit: &Kit, hsv: &mut Hsv) -> bool {
    let c = &kit.c;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), c.builder_hue_height), Sense::click_and_drag());
    let steps = c.builder_picker_steps_count.max(1);
    let mut mesh = egui::Mesh::default();
    for step in 0..=steps {
        let h = step as f32 / steps as f32;
        let Srgb8 { r, g, b } = Hsv { h, s: 1.0, v: 1.0 }.srgb();
        let x = rect.left() + h * rect.width();
        mesh.colored_vertex(Pos2::new(x, rect.top()), Color32::from_rgb(r, g, b));
        mesh.colored_vertex(Pos2::new(x, rect.bottom()), Color32::from_rgb(r, g, b));
    }
    for step in 0..steps {
        let at = step + step;
        mesh.add_triangle(at, at + 1, at + 1 + 1);
        mesh.add_triangle(at + 1, at + 1 + 1 + 1, at + 1 + 1);
    }
    ui.painter().add(egui::Shape::mesh(mesh));
    let mut changed = false;
    if let Some(at) = response.interact_pointer_pos() {
        hsv.h = ((at.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        changed = response.dragged() || response.clicked();
    }
    let knob = Pos2::new(rect.left() + hsv.h * rect.width(), rect.center().y);
    ui.painter().circle_stroke(knob, f32::midpoint(c.builder_picker_knob_size, 0.0), Stroke::new(c.focus_stroke, kit.ink(c.overlay_ink)));
    changed
}

fn picker(ctx: &egui::Context, kit: &Kit, pick: Pick, anchor: Rect, colour: Option<scene_style::Colour>) -> Option<scene_style::Colour> {
    let id = picker_id(pick);
    if !kit_ui::popover_is_open(ctx, id) {
        return None;
    }
    let base = colour.unwrap_or(scene_style::Colour::opaque(Srgb8::new(0, 0, 0)));
    let hsv_key = id.with("hsv");
    let mut hsv = ctx.data(|data| data.get_temp::<(Srgb8, Hsv)>(hsv_key)).filter(|(held, _)| *held == base.srgb).map_or_else(|| Hsv::of(base.srgb), |(_, hsv)| hsv);
    let mut chosen = None;
    let label = pick.label();
    let config = kit_ui::PopoverConfig::new(id, kit_ui::AnchorRect::of(anchor), &label).align(kit_ui::PopoverAlign::End).width(kit.c.builder_picker_width).opener(kit_ui::popover_opener(ctx, id));
    kit_ui::popover(ctx, kit, config, |ui, _, kit| {
        let c = &kit.c;
        ui.spacing_mut().item_spacing.y = kit.space(SpaceRole::Sm);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(kit.text(&label, TypeRole::BodyStrong, c.overlay_ink));
                ui.label(kit.text(CHOOSE_A_COLOUR, TypeRole::Label, c.quiet_ink));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                swatch(ui, kit, c.builder_series_swatch_size, Some(paint(base)), &label);
            });
        });
        let moved = sv_plane(ui, kit, &mut hsv) | hue_strip(ui, kit, &mut hsv);
        if moved {
            chosen = Some(scene_style::Colour::new(hsv.srgb(), base.alpha));
        }
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(kit.text(HEX, c.group_font, c.quiet_ink));
                if let Some(typed) = hex_field(ui, kit, id.with("hex"), HEX, Some(base)) {
                    chosen = Some(typed);
                }
            });
            ui.vertical(|ui| {
                ui.label(kit.text(RGB, c.group_font, c.quiet_ink));
                let shown = format!("{}, {}, {}", base.srgb.r, base.srgb.g, base.srgb.b);
                let rgb_id = id.with("rgb");
                let mut draft = crate::arrange::drafted(ui, rgb_id, shown.clone());
                let response = kit_ui::field(ui, kit, &mut draft, RGB, rgb_id);
                crate::arrange::keep(ui, rgb_id, &draft);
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

fn colour_row(ui: &mut Ui, kit: &Kit, state: &mut State, field: &Field<'_>, (theme, half): (&Theme, Half), acts: &mut Vec<Act>) {
    let c = &kit.c;
    let values = half_of(theme, half);
    let colour = current(kit, values, field.pick);
    let selected = state.selected == Some(field.pick);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), c.builder_row_height), Sense::hover());
    if selected {
        ui.painter().rect_filled(rect, kit.radius(c.control_radius), kit.ink(c.row_selected_band));
        ui.painter().rect_stroke(rect, kit.radius(c.control_radius), Stroke::new(c.control_stroke, kit.ink(c.focus_line)), StrokeKind::Inside);
    }
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(kit.space(SpaceRole::Xs), 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
        ui.spacing_mut().item_spacing.x = kit.space(SpaceRole::Sm);
        let label = field.pick.label();
        let name = ui.add(egui::Label::new(kit.text(&label, TypeRole::Body, if selected { c.overlay_ink } else { c.quiet_ink })).sense(Sense::click()).truncate());
        let name = if field.usage.is_empty() { name } else { kit_ui::on_hover_tooltip(name, kit, field.usage, true) };
        if name.clicked() {
            state.selected = if selected { None } else { Some(field.pick) };
        }
        if let Some((badge, ink)) = &field.badge {
            ui.label(kit.text(badge, TypeRole::Data, *ink));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(typed) = hex_field(ui, kit, egui::Id::new(("theme editor hex", field.pick, half)), &label, colour) {
                edit(acts, with_colour(theme, half, field.pick, Some(typed)));
            }
            let opened = swatch(ui, kit, c.builder_swatch_size, colour.map(paint), &label);
            if opened.clicked() {
                state.selected = Some(field.pick);
                kit_ui::popover_toggle(ui.ctx(), picker_id(field.pick), Some(opened.id));
            }
            if let Some(chosen) = picker(ui.ctx(), kit, field.pick, opened.rect, colour) {
                edit(acts, with_colour(theme, half, field.pick, Some(chosen)));
            }
            if field.resettable && input_text(values, field.pick).is_some() {
                let reset = crate::icons::button(ui, kit, Icon::Undo, c.popover_action_size, c.popover_small_icon_size, &format!("{BACK_TO_DERIVED}: {label}"), true);
                if kit_ui::on_hover_tooltip(reset, kit, BACK_TO_DERIVED, true).clicked() {
                    edit(acts, with_colour(theme, half, field.pick, None));
                }
            }
        });
    });
}

fn heading(ui: &mut Ui, kit: &Kit, title: &str, detail: Option<&str>, trailing: impl FnOnce(&mut Ui)) {
    let c = &kit.c;
    ui.add_space(c.builder_section_gap);
    let (line, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), c.control_stroke), Sense::hover());
    ui.painter().rect_filled(line, 0.0, kit.ink(c.divider_line));
    ui.add_space(kit.space(SpaceRole::Sm));
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(kit.text(title, TypeRole::BodyStrong, c.overlay_ink));
            if let Some(detail) = detail {
                ui.label(kit.text(detail, TypeRole::Label, c.quiet_ink));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), trailing);
    });
    ui.add_space(kit.space(SpaceRole::Xs));
}

fn labelled(ui: &mut Ui, kit: &Kit, label: &str, add: impl FnOnce(&mut Ui)) {
    let c = &kit.c;
    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), c.builder_row_height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.scope(|ui| {
            ui.set_width(c.builder_label_width);
            ui.label(kit.text(label, TypeRole::Body, c.quiet_ink));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = kit.space(SpaceRole::Sm);
            add(ui);
        });
    });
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

fn colours(ui: &mut Ui, kit: &Kit, state: &mut State, (theme, half, refused): (&Theme, Half, Option<&str>), acts: &mut Vec<Act>) {
    let c = &kit.c;
    let mut advanced = state.advanced;
    heading(ui, kit, COLOURS, (!advanced).then_some(TWO_COLOURS), |ui| {
        kit_ui::switch(ui, kit, &mut advanced, ADVANCED);
        ui.label(kit.text(ADVANCED, TypeRole::Body, c.quiet_ink));
    });
    state.advanced = advanced;
    if let Some(why) = refused {
        kit_ui::notice(ui, kit, kit_ui::Severity::Error, &format!("{CANT_DRAW}: {why}"), None);
        ui.add_space(kit.space(SpaceRole::Xs));
    }
    let row = |ui: &mut Ui, state: &mut State, pick: Pick, acts: &mut Vec<Act>, usage: &str| {
        let badge = match pick {
            Pick::Role(role) => contrast_badge(kit, role),
            _ => None,
        };
        let resettable = matches!(pick, Pick::Role(_) | Pick::Series(_));
        colour_row(ui, kit, state, &Field { pick, badge, resettable, usage }, (theme, half), acts);
    };
    if !state.advanced {
        row(ui, state, Pick::Background, acts, ColourRole::SurfaceCanvas.usage());
        row(ui, state, Pick::Accent, acts, ColourRole::Accent.usage());
        row(ui, state, Pick::Glow, acts, ColourRole::BackdropGlowB.usage());
        labelled(ui, kit, CONTRAST, |ui| {
            let values = half_of(theme, half);
            let mut value = f32::from(values.contrast);
            let range = f32::from(*app_state::look::CONTRAST.start())..=f32::from(*app_state::look::CONTRAST.end());
            let readout = format!("{value:.0}");
            if page::slider(ui, kit, CONTRAST, &mut value, range, &readout).changed() && value.round() as u8 != values.contrast {
                let mut next = theme.clone();
                next.half_mut(half).contrast = value.round() as u8;
                edit(acts, next);
            }
        });
        ui.add_space(kit.space(SpaceRole::Xs));
        ui.label(kit.text(DERIVED, c.group_font, c.quiet_ink));
        let derived = [ColourRole::GlassPanelFlat, ColourRole::TextPrimary, ColourRole::TextSecondary, ColourRole::TextTertiary, ColourRole::HairlineStrong, ColourRole::Positive, ColourRole::Negative, ColourRole::Warning];
        strip(ui, kit, &derived.map(|role| paint(kit.tokens.colour(role))));
        let series: Vec<Color32> = (0..shown_series()).filter_map(|slot| kit.tokens.series.slot(slot)).map(paint).collect();
        strip(ui, kit, &series);
        return;
    }
    let filter_id = egui::Id::new("theme editor filter");
    ui.scope(|ui| {
        kit_ui::field(ui, kit, &mut state.filter, FILTER, filter_id);
    });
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
        ui.add_space(kit.space(SpaceRole::Sm));
        ui.label(kit.text(group, c.group_font, c.quiet_ink));
        for role in roles {
            row(ui, state, Pick::Role(role), acts, role.usage());
        }
    }
    if query.is_empty() || CHART_COLOURS.to_lowercase().contains(&query) {
        ui.add_space(kit.space(SpaceRole::Sm));
        ui.label(kit.text(CHART_COLOURS, c.group_font, c.quiet_ink));
        let shown = if state.more_series { kit.tokens.series.len() } else { shown_series().min(kit.tokens.series.len()) };
        for slot in 0..shown {
            row(ui, state, Pick::Series(slot), acts, "");
        }
        let rest = kit.tokens.series.len().saturating_sub(shown_series());
        let more = if state.more_series { FEWER_SERIES.to_owned() } else { format!("{rest} {MORE_SERIES}") };
        if rest > 0 && kit_ui::button(ui, kit, Kind::Secondary, Size::Small, &more).clicked() {
            state.more_series = !state.more_series;
        }
        let series_refused = refused.filter(|why| why.contains("series"));
        ui.horizontal(|ui| match series_refused {
            Some(why) => {
                crate::icons::draw(ui, c.popover_small_icon_size, Icon::Alert, kit.ink(c.error_ink));
                ui.add(egui::Label::new(kit.text(why, TypeRole::Label, c.error_ink)).wrap());
            }
            None => {
                crate::icons::draw(ui, c.popover_small_icon_size, Icon::Check, kit.ink(c.positive_ink));
                ui.label(kit.text(COLOUR_BLIND_SAFE, TypeRole::Label, c.quiet_ink));
            }
        });
    }
}

fn strip(ui: &mut Ui, kit: &Kit, colours: &[Color32]) {
    let c = &kit.c;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), c.builder_chip_height), Sense::hover());
    let width = rect.width() / colours.len().max(1) as f32;
    for (at, colour) in colours.iter().enumerate() {
        ui.painter().rect_filled(Rect::from_min_size(Pos2::new(rect.left() + width * at as f32, rect.top()), Vec2::new(width, rect.height())), 0.0, *colour);
    }
    ui.painter().rect_stroke(rect, kit.radius(c.chip_radius), Stroke::new(c.control_stroke, kit.ink(c.divider_line)), StrokeKind::Inside);
    ui.add_space(kit.space(SpaceRole::Xs));
}

fn style(ui: &mut Ui, kit: &Kit, theme: &Theme, acts: &mut Vec<Act>) {
    let s = &theme.style;
    heading(ui, kit, STYLE, None, |_| {});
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
    labelled(ui, kit, BACKDROP, |ui| {
        page::choice(ui, kit, backdrop, &[(Kindof::Ambient, "Ambient"), (Kindof::Solid, "Solid"), (Kindof::Image, "Image"), (Kindof::Clear, "Clear")], |picked| match picked {
            Kindof::Ambient => edit(acts, with(&|t| t.style.backdrop = Backdrop::Ambient)),
            Kindof::Solid => edit(acts, with(&|t| t.style.backdrop = Backdrop::Solid)),
            Kindof::Clear => edit(acts, with(&|t| t.style.backdrop = Backdrop::Clear)),
            Kindof::Image => acts.push(Act::PickImage),
        });
    });
    labelled(ui, kit, PATTERN, |ui| {
        page::choice(ui, kit, s.pattern, &[(Pattern::None, "None"), (Pattern::Grid, "Grid"), (Pattern::Grain, "Grain"), (Pattern::Contours, "Contours"), (Pattern::Scanlines, "Scan")], |pattern| edit(acts, with(&|t| t.style.pattern = pattern)));
    });
    labelled(ui, kit, PANELS, |ui| {
        page::choice(ui, kit, s.panels, &[(Panels::Glass, "Glass"), (Panels::Flat, "Flat"), (Panels::Outlined, "Outlined")], |panels| edit(acts, with(&|t| t.style.panels = panels)));
    });
    labelled(ui, kit, GLASS, |ui| {
        let mut value = f32::from(s.glass);
        let range = f32::from(*app_state::look::GLASS.start())..=f32::from(*app_state::look::GLASS.end());
        let readout = format!("{value:.0}%");
        if page::slider(ui, kit, GLASS, &mut value, range, &readout).changed() && value.round() as u8 != s.glass {
            edit(acts, with(&|t| t.style.glass = value.round() as u8));
        }
    });
}

fn corners(ui: &mut Ui, kit: &Kit, state: &mut State, theme: &Theme, acts: &mut Vec<Act>) {
    let corners = theme.style.corners;
    let mut advanced = state.corners_advanced;
    heading(ui, kit, CORNERS, None, |ui| {
        kit_ui::switch(ui, kit, &mut advanced, &format!("{CORNERS} {ADVANCED}"));
        ui.label(kit.text(ADVANCED, TypeRole::Body, kit.c.quiet_ink));
    });
    state.corners_advanced = advanced;
    labelled(ui, kit, CORNERS, |ui| {
        let mut value = f32::from(corners.scale);
        let range = f32::from(*app_state::look::CORNER_SCALE.start())..=f32::from(*app_state::look::CORNER_SCALE.end());
        let readout = format!("{value:.0}%");
        if page::slider(ui, kit, CORNERS, &mut value, range, &readout).changed() && value.round() as u16 != corners.scale {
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
        labelled(ui, kit, role.label(), |ui| {
            let now = corners.get(role);
            let at = match now {
                Corner::Points(points) => points,
                Corner::Round => round_at,
            };
            let mut value = f32::from(at);
            let readout = match now {
                Corner::Points(points) => format!("{points} px"),
                Corner::Round => ROUND.to_owned(),
            };
            if page::slider(ui, kit, role.label(), &mut value, 0.0..=f32::from(round_at), &readout).changed() {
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

fn fonts(ui: &mut Ui, kit: &Kit, theme: &Theme, installed: Option<&[scene_text::InstalledFamily]>, acts: &mut Vec<Act>) {
    heading(ui, kit, FONTS, None, |_| {});
    let options = families(installed);
    for role in FontRole::ALL {
        labelled(ui, kit, role.label(), |ui| {
            let now = theme.style.fonts.get(role);
            let current = if now.trim().is_empty() { app_state::look::BUNDLED_FONT.to_owned() } else { now.to_owned() };
            if let Some(family) = page::select(ui, kit, egui::Id::new(("theme editor font", role)), role.label(), &current, &options) {
                let mut next = theme.clone();
                next.style.fonts = theme.style.fonts.with(role, &family);
                edit(acts, next);
            }
        });
    }
}

pub fn panel(ctx: &egui::Context, kit: &Kit, app: &App, (refused, installed): (&DraftRefused, Option<&[scene_text::InstalledFamily]>), acts: &mut Vec<Act>) {
    let ThemeEditor::Editing { base, draft, half } = app.theme() else {
        ctx.data_mut(|data| data.remove::<State>(state_id()));
        return;
    };
    let (theme, half) = (draft, *half);
    let c = &kit.c;
    let mut state = ctx.data(|data| data.get_temp::<State>(state_id())).unwrap_or_default();
    let screen = ctx.content_rect();
    let width = if state.minimised { c.builder_minimised_width } else { state.size.map_or(c.builder_width, |size| size.x).max(c.builder_min_width) };
    let height = if state.minimised { c.builder_header_height } else { state.size.map_or(screen.height() - c.builder_margin - c.builder_margin, |size| size.y).max(c.builder_min_height) };
    let at = state.at.unwrap_or_else(|| Pos2::new(screen.right() - width - c.builder_margin, screen.top() + c.builder_margin));
    let at = Pos2::new(at.x.clamp(screen.left(), (screen.right() - width).max(screen.left())), at.y.clamp(screen.top(), (screen.bottom() - c.builder_header_height).max(screen.top())));
    let id = egui::Id::new("theme editor");
    let plate = kit_ui::overlay_plate(kit, kit_ui::SurfaceLevel::Window).inner_margin(egui::Margin::ZERO);
    let title = if base.is_some() { EDIT_THEME } else { CREATE_THEME };
    let editor_layer = egui::LayerId::new(egui::Order::Foreground, id);
    let inspect_layer = egui::LayerId::new(egui::Order::Foreground, id.with("inspect"));
    let outline_layer = egui::LayerId::new(egui::Order::Middle, id.with("outlines"));
    let skip = [editor_layer, inspect_layer, outline_layer];
    let refusal = match half {
        Half::Dark => refused.dark.as_deref(),
        Half::Light => refused.light.as_deref(),
    };
    if state.inspecting {
        let pointer = ctx.input(|input| input.pointer.hover_pos());
        let hovered = pointer.and_then(|at| role_at(ctx, kit, at, &skip));
        let shield = egui::Area::new(id.with("inspect")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| ui.allocate_response(screen.size(), Sense::click()));
        let painter = ctx.layer_painter(outline_layer);
        if let Some((role, rect)) = hovered {
            painter.rect_stroke(rect.expand(c.builder_outline_gap), kit.radius(c.chip_radius), Stroke::new(c.builder_outline_stroke, kit.ink(c.focus_line)), StrokeKind::Outside);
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
        let rects = uses(ctx, paint(colour), &skip);
        let painter = ctx.layer_painter(outline_layer);
        for rect in &rects {
            painter.rect_stroke(rect.expand(c.builder_outline_gap), kit.radius(c.chip_radius), Stroke::new(c.builder_outline_stroke, kit.ink(c.focus_line)), StrokeKind::Outside);
        }
        count = Some(rects.len());
    }
    let subtitle = match (state.selected, count) {
        (Some(pick), Some(count)) => format!("{} · {count} {}", pick.label(), if count == 1 { "use" } else { "uses" }),
        (Some(pick), None) => pick.label(),
        _ => SELECT_A_COLOUR.to_owned(),
    };
    egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(at).show(ctx, |ui| {
        ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
            node.set_role(egui::accesskit::Role::Dialog);
            node.set_label(title);
        });
        plate.show(ui, |ui| {
            ui.set_min_size(Vec2::new(width, height));
            ui.set_max_size(Vec2::new(width, height));
            let rect = Rect::from_min_size(ui.max_rect().min, Vec2::new(width, height));
            let header = Rect::from_min_size(rect.min, Vec2::new(width, c.builder_header_height));
            let drag = ui.interact(header, id.with("drag"), Sense::drag());
            if drag.dragged() {
                state.at = Some(at + drag.drag_delta());
            }
            ui.scope_builder(egui::UiBuilder::new().max_rect(header.shrink2(Vec2::new(c.builder_pad_x, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
                ui.spacing_mut().item_spacing.x = kit.space(SpaceRole::Sm);
                ui.label(kit.text(title, TypeRole::BodyStrong, c.overlay_ink));
                if !state.minimised {
                    ui.add(egui::Label::new(kit.text(&subtitle, TypeRole::Label, c.quiet_ink)).truncate());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = kit.space(SpaceRole::Xs);
                    let close = crate::icons::button(ui, kit, Icon::Close, c.popover_action_size, c.popover_small_icon_size, CLOSE, true);
                    if kit_ui::on_hover_tooltip(close, kit, CLOSE, true).clicked() {
                        acts.push(Act::app(AppEvent::Theme(ThemeEvent::Cancel)));
                    }
                    let fold = if state.minimised { RESTORE } else { MINIMISE };
                    let minimise = crate::icons::button(ui, kit, if state.minimised { Icon::ChevronDown } else { Icon::Minus }, c.popover_action_size, c.popover_small_icon_size, fold, true);
                    if kit_ui::on_hover_tooltip(minimise, kit, fold, true).clicked() {
                        state.minimised = !state.minimised;
                    }
                    if !state.minimised {
                        let kind = if state.inspecting { Kind::Primary } else { Kind::Quiet };
                        if kit_ui::button_with_icon(ui, kit, kind, Size::Small, Icon::Target, INSPECT).clicked() {
                            state.inspecting = !state.inspecting;
                        }
                    }
                });
            });
            if state.minimised {
                return;
            }
            ui.painter().hline(rect.x_range(), header.bottom(), Stroke::new(c.control_stroke, kit.ink(c.divider_line)));
            let footer_height = c.builder_header_height;
            let footer = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - footer_height), rect.max);
            let body = Rect::from_min_max(Pos2::new(rect.left(), header.bottom()), Pos2::new(rect.right(), footer.top()));
            ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                egui::ScrollArea::vertical().id_salt(id.with("body")).auto_shrink([false, false]).show(ui, |ui| {
                    egui::Frame::new().inner_margin(egui::Margin::symmetric(c.builder_pad_x.round() as i8, c.builder_section_gap.round() as i8)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = kit.space(SpaceRole::Xs);
                        ui.label(kit.text(NAME, c.group_font, c.quiet_ink));
                        let name_id = id.with("name");
                        let mut name = crate::arrange::drafted(ui, name_id, theme.name.clone());
                        let response = kit_ui::field(ui, kit, &mut name, NAME, name_id);
                        crate::arrange::keep(ui, name_id, &name);
                        if response.lost_focus() && name != theme.name {
                            let mut next = theme.clone();
                            next.name = name;
                            edit(acts, next);
                        }
                        labelled(ui, kit, APPEARANCE, |ui| {
                            page::choice(ui, kit, half, &[(Half::Light, "Light"), (Half::Dark, "Dark")], |picked| acts.push(Act::app(AppEvent::Theme(ThemeEvent::Half(picked)))));
                        });
                        colours(ui, kit, &mut state, (theme, half, refusal), acts);
                        style(ui, kit, theme, acts);
                        corners(ui, kit, &mut state, theme, acts);
                        fonts(ui, kit, theme, installed, acts);
                    });
                });
            });
            ui.painter().hline(rect.x_range(), footer.top(), Stroke::new(c.control_stroke, kit.ink(c.divider_line)));
            ui.scope_builder(egui::UiBuilder::new().max_rect(footer.shrink2(Vec2::new(c.builder_pad_x, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
                ui.spacing_mut().item_spacing.x = c.button_gap;
                let save = if base.is_some() { SAVE_CHANGES } else { CREATE_THEME };
                if kit_ui::button(ui, kit, Kind::Primary, Size::Small, save).clicked() {
                    acts.push(Act::app(AppEvent::Theme(ThemeEvent::Save)));
                }
                if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, CANCEL).clicked() {
                    acts.push(Act::app(AppEvent::Theme(ThemeEvent::Cancel)));
                }
            });
            let grip = Rect::from_min_size(rect.max - Vec2::splat(c.popover_action_size), Vec2::splat(c.popover_action_size));
            let resize = ui.interact(grip, id.with("resize"), Sense::drag());
            if resize.hovered() || resize.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
            }
            if resize.dragged() {
                state.size = Some(Vec2::new(width, height) + resize.drag_delta());
            }
        });
    });
    ctx.data_mut(|data| data.insert_temp(state_id(), state));
}

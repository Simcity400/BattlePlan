use std::f32::consts::{FRAC_PI_4, PI};

use app_state::app::AppEvent;
use app_state::settings::{Scheme, Settings, Theme, ThemeEvent};
use egui::{Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use scene_style::{ColourRole, Mode, SpaceRole, ThemeKind, TypeRole};

use crate::chrome::Act;
use crate::components::{self as kit_ui, Confirmation, Kit, MenuItem};
use crate::icons::Icon;
use crate::settings_page::{self as page, DELETE_THEME, DELETE_THEME_DETAIL, DELETE_THEME_TITLE, DUPLICATE_THEME, EDIT_THEME, EXPORT_THEME, THEME_ACTIONS};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Wire {
    canvas: Color32,
    side: Color32,
    panel: Color32,
    line: Color32,
    accent: Color32,
}

fn wire(theme: &Theme, mode: Mode) -> Option<Wire> {
    let derived = app_state::look::derive(theme, mode, app_state::settings::ChartMotion::Smooth).ok()?;
    let colour = |role| crate::style::paint(derived.colour().get(role));
    Some(Wire {
        canvas: colour(ColourRole::SurfaceCanvas),
        side: colour(ColourRole::GlassChromeFlat),
        panel: colour(ColourRole::GlassPanelFlat),
        line: colour(ColourRole::Hairline),
        accent: colour(ColourRole::Accent),
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Wires {
    light: Option<Wire>,
    dark: Option<Wire>,
}

fn wires(ui: &Ui, theme: &Theme) -> Wires {
    let key = egui::Id::new(("scheme wires", format!("{:?}{:?}{:?}", theme.dark, theme.light, theme.style)));
    if let Some(held) = ui.data(|data| data.get_temp::<Wires>(key)) {
        return held;
    }
    let made = Wires { light: wire(theme, Mode::Light), dark: wire(theme, Mode::Dark) };
    ui.data_mut(|data| data.insert_temp(key, made));
    made
}

fn paint_wire(ui: &Ui, kit: &Kit, rect: Rect, wire: &Wire) {
    let c = &kit.c;
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0.0, wire.canvas);
    let side = Rect::from_min_max(rect.min, Pos2::new(rect.left() + rect.width() * c.settings_wire_side_ratio, rect.bottom()));
    painter.rect_filled(side, 0.0, wire.side);
    painter.vline(side.right(), side.y_range(), Stroke::new(c.control_stroke, wire.line));
    let inset = rect.width() * c.settings_wire_inset_ratio;
    let gap = c.settings_wire_gap;
    let left = side.right() + inset;
    let right = rect.right() - inset;
    let bar = Rect::from_min_max(Pos2::new(left, rect.top() + gap), Pos2::new(right, rect.top() + gap + c.settings_wire_bar_height));
    let radius = kit.radius(c.chip_radius);
    let panel = |r: Rect| {
        painter.rect_filled(r, radius, wire.panel);
        painter.rect_stroke(r, radius, Stroke::new(c.control_stroke, wire.line), StrokeKind::Inside);
    };
    panel(bar);
    let top = bar.bottom() + gap;
    let middle = f32::midpoint(left, right);
    let tall = Rect::from_min_max(Pos2::new(left, top), Pos2::new(middle - f32::midpoint(gap, 0.0), rect.bottom() - gap));
    let upper = Rect::from_min_max(Pos2::new(middle + f32::midpoint(gap, 0.0), top), Pos2::new(right, f32::midpoint(top, rect.bottom()) - f32::midpoint(gap, 0.0)));
    let lower = Rect::from_min_max(Pos2::new(upper.left(), upper.bottom() + gap), Pos2::new(right, rect.bottom() - gap));
    for r in [tall, upper, lower] {
        panel(r);
    }
    let mark = Rect::from_min_size(tall.min + Vec2::splat(gap), Vec2::new((tall.width() - gap - gap) * (1.0 - c.settings_wire_side_ratio), c.settings_wire_bar_height));
    painter.rect_filled(mark.intersect(tall), radius, wire.accent);
}

pub fn scheme_tiles(ui: &mut Ui, kit: &Kit, settings: &Settings, out: &mut Vec<Settings>) {
    let c = &kit.c;
    let theme = app_state::look::chosen(settings);
    let Wires { light, dark } = wires(ui, &theme);
    let columns = c.settings_tile_columns_count as f32;
    let width = ((ui.available_width() - c.settings_tile_gap * (columns - 1.0)) / columns).max(0.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = c.settings_tile_gap;
        for (scheme, label) in [(Scheme::System, "System"), (Scheme::Light, "Light"), (Scheme::Dark, "Dark")] {
            let chosen = settings.appearance.scheme == scheme;
            let label_height = kit.font(TypeRole::Body).size + kit.space(SpaceRole::Sm);
            let (rect, response) = ui.allocate_exact_size(Vec2::new(width, c.settings_tile_height + c.settings_tile_pad + c.settings_tile_pad + label_height), Sense::click());
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, chosen, format!("Colour Scheme: {label}")));
            let radius = kit.radius(c.overlay_radius);
            let fill = if chosen { kit.ink(c.row_selected_band) } else if response.hovered() { kit.ink(c.row_hover_band) } else { kit.ink(c.button_band) };
            ui.painter().rect_filled(rect, radius, fill);
            let (stroke, ink) = if chosen { (Stroke::new(c.settings_selected_stroke, kit.ink(c.focus_line)), c.overlay_ink) } else { (Stroke::new(c.control_stroke, kit.ink(c.divider_line)), c.quiet_ink) };
            ui.painter().rect_stroke(rect, radius, stroke, StrokeKind::Inside);
            let preview = Rect::from_min_size(rect.min + Vec2::splat(c.settings_tile_pad), Vec2::new(rect.width() - c.settings_tile_pad - c.settings_tile_pad, c.settings_tile_height));
            match scheme {
                Scheme::System => {
                    let half = Rect::from_min_max(preview.min, Pos2::new(preview.center().x, preview.bottom()));
                    if let Some(light) = &light {
                        paint_wire(ui, kit, half, light);
                    }
                    if let Some(dark) = &dark {
                        paint_wire(ui, kit, Rect::from_min_max(Pos2::new(half.right(), preview.top()), preview.max), dark);
                    }
                }
                Scheme::Light => {
                    if let Some(light) = &light {
                        paint_wire(ui, kit, preview, light);
                    }
                }
                Scheme::Dark => {
                    if let Some(dark) = &dark {
                        paint_wire(ui, kit, preview, dark);
                    }
                }
            }
            ui.painter().rect_stroke(preview, kit.radius(c.control_radius), Stroke::new(c.control_stroke, kit.ink(c.divider_line)), StrokeKind::Outside);
            let text = ui.painter().layout_no_wrap(label.to_owned(), kit.font(TypeRole::Body), kit.ink(ink));
            ui.painter().galley(Pos2::new(preview.left(), preview.bottom() + kit.space(SpaceRole::Xs)), text, kit.ink(ink));
            if response.clicked() && !chosen {
                let mut next = settings.clone();
                next.appearance.scheme = scheme;
                out.push(next);
            }
        }
    });
}

fn colour_of(text: &str) -> Option<Color32> {
    app_state::look::parse_colour(text).ok().map(crate::style::paint)
}

fn split_dot(ui: &Ui, kit: &Kit, centre: Pos2, radius: f32, base: Color32, accent: Color32) {
    let c = &kit.c;
    let painter = ui.painter();
    painter.circle_filled(centre, radius, base);
    let steps = c.builder_picker_steps_count.max(1);
    let start = -FRAC_PI_4;
    let points: Vec<Pos2> = (0..=steps).map(|step| start + PI * step as f32 / steps as f32).map(|a| centre + Vec2::new(a.cos(), a.sin()) * radius).collect();
    painter.add(egui::Shape::convex_polygon(points, accent, Stroke::NONE));
    painter.circle_stroke(centre, radius, Stroke::new(c.control_stroke, kit.ink(c.divider_line)));
}

struct Card<'a> {
    theme: &'a Theme,
    subtitle: &'a str,
    built_in: bool,
}

fn menu_id(theme: &Theme) -> egui::Id {
    egui::Id::new(("theme card menu", theme.id.clone()))
}

fn card(ui: &mut Ui, kit: &Kit, card: &Card<'_>, width: f32, settings: &Settings, out: &mut Vec<Settings>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let theme = card.theme;
    let chosen = settings.appearance.theme == theme.id;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, c.settings_theme_card_height), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, chosen, format!("Theme: {}", theme.name)));
    let radius = kit.radius(c.overlay_radius);
    let fill = if response.hovered() { kit.ink(c.row_hover_band) } else { kit.ink(c.button_band) };
    ui.painter().rect_filled(rect, radius, fill);
    let stroke = if chosen { Stroke::new(c.settings_selected_stroke, kit.ink(c.focus_line)) } else { Stroke::new(c.control_stroke, kit.ink(c.divider_line)) };
    ui.painter().rect_stroke(rect, radius, stroke, StrokeKind::Inside);
    let dot = f32::midpoint(c.settings_theme_dot_size, 0.0);
    let left = rect.left() + c.settings_tile_pad + c.settings_tile_pad;
    for (at, half) in [&theme.light, &theme.dark].into_iter().enumerate() {
        let (Some(base), Some(accent)) = (colour_of(&half.canvas), colour_of(&half.accent)) else { continue };
        split_dot(ui, kit, Pos2::new(left + dot + c.settings_theme_dot_step * at as f32, rect.center().y), dot, base, accent);
    }
    let text_left = left + c.settings_theme_dot_size + c.settings_theme_dot_step + kit.space(SpaceRole::Sm);
    let more = Rect::from_center_size(Pos2::new(rect.right() - c.settings_tile_pad - f32::midpoint(c.popover_action_size, 0.0), rect.center().y), Vec2::splat(c.popover_action_size));
    let room = (more.left() - text_left - kit.space(SpaceRole::Xs)).max(0.0);
    let name = egui::WidgetText::from(kit.text(&theme.name, TypeRole::BodyStrong, c.overlay_ink)).into_galley(ui, Some(egui::TextWrapMode::Truncate), room, egui::TextStyle::Body);
    let sub = egui::WidgetText::from(kit.text(card.subtitle, TypeRole::Label, c.quiet_ink)).into_galley(ui, Some(egui::TextWrapMode::Truncate), room, egui::TextStyle::Body);
    let top = rect.center().y - f32::midpoint(name.size().y + sub.size().y, 0.0);
    let name_h = name.size().y;
    ui.painter().galley(Pos2::new(text_left, top), name, kit.ink(c.overlay_ink));
    ui.painter().galley(Pos2::new(text_left, top + name_h), sub, kit.ink(c.quiet_ink));
    let id = menu_id(theme);
    let open = ui.data(|data| data.get_temp::<bool>(id).unwrap_or(false));
    let more_response = ui.put(more, |ui: &mut Ui| crate::icons::button(ui, kit, Icon::More, c.popover_action_size, c.popover_small_icon_size, &format!("{THEME_ACTIONS}: {}", theme.name), true));
    if more_response.clicked() {
        ui.data_mut(|data| data.insert_temp(id, !open));
        if !open {
            kit_ui::popover_open(ui.ctx(), id.with("menu"), Some(more_response.id));
        }
    } else if response.clicked() && !chosen {
        let mut next = settings.clone();
        next.appearance.theme = theme.id.clone();
        out.push(next);
    }
    if !ui.data(|data| data.get_temp::<bool>(id).unwrap_or(false)) {
        return;
    }
    let items: Vec<MenuItem<'_>> = if card.built_in {
        vec![MenuItem::new(DUPLICATE_THEME).icon(Icon::Copy)]
    } else {
        vec![
            MenuItem::new(EDIT_THEME).icon(Icon::Edit),
            MenuItem::new(DUPLICATE_THEME).icon(Icon::Copy),
            MenuItem::new(EXPORT_THEME).icon(Icon::Download),
            MenuItem::new(DELETE_THEME).icon(Icon::Trash).danger(true).confirm(Confirmation { title: DELETE_THEME_TITLE, detail: DELETE_THEME_DETAIL, action: DELETE_THEME }),
        ]
    };
    let outcome = kit_ui::context_menu(ui.ctx(), kit, id.with("menu"), kit_ui::AnchorRect::of(more_response.rect), THEME_ACTIONS, &items);
    if outcome.closed || outcome.chosen.is_some() {
        ui.data_mut(|data| data.remove::<bool>(id));
    }
    match outcome.chosen.and_then(|at| items.get(at)).map(|item| item.label) {
        Some(EDIT_THEME) => acts.push(Act::app(AppEvent::Theme(ThemeEvent::Begin { base: Some(theme.clone()), draft: theme.clone(), half: page::editing_half(kit) }))),
        Some(DUPLICATE_THEME) => {
            let copy = page::duplicate(settings, theme);
            let mut next = settings.with_theme(copy.clone(), None);
            next.appearance.theme = copy.id;
            out.push(next);
        }
        Some(EXPORT_THEME) => acts.push(Act::PickExport(theme.clone())),
        Some(DELETE_THEME) => out.push(settings.without_theme(&theme.id)),
        _ => {}
    }
}

fn grid(ui: &mut Ui, kit: &Kit, title: &str, cards: &[Card<'_>], settings: &Settings, out: &mut Vec<Settings>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    if cards.is_empty() {
        return;
    }
    ui.label(kit.text(title, c.group_font, c.quiet_ink));
    ui.add_space(kit.space(SpaceRole::Xs));
    let columns = c.settings_theme_columns_count.max(1) as usize;
    let gap = kit.space(SpaceRole::Sm);
    let width = ((ui.available_width() - gap * (columns as f32 - 1.0)) / columns as f32).max(0.0);
    for chunk in cards.chunks(columns) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for one in chunk {
                card(ui, kit, one, width, settings, out, acts);
            }
        });
        ui.add_space(gap);
    }
}

pub fn library(ui: &mut Ui, kit: &Kit, settings: &Settings, out: &mut Vec<Settings>, acts: &mut Vec<Act>) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let custom = page::CUSTOM;
        let yours: Vec<Card<'_>> = settings.themes.iter().map(|theme| Card { theme, subtitle: custom, built_in: false }).collect();
        let built: Vec<(Theme, &'static scene_style::BuiltInTheme)> = app_state::look::built_ins().map(|built| (app_state::look::built_in_theme(built), built)).collect();
        let of = |kinds: &[ThemeKind]| built.iter().filter(|(_, b)| kinds.contains(&b.kind)).map(|(theme, b)| Card { theme, subtitle: b.mood, built_in: true }).collect::<Vec<_>>();
        grid(ui, kit, page::YOURS, &yours, settings, out, acts);
        grid(ui, kit, page::BUILT_IN_GROUP, &of(&[ThemeKind::BuiltIn, ThemeKind::Palette]), settings, out, acts);
        grid(ui, kit, page::SIGNATURE, &of(&[ThemeKind::Signature]), settings, out, acts);
    });
}

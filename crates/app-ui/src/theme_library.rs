use app_state::app::AppEvent;
use app_state::settings::{Scheme, Settings, Theme, ThemeEvent};
use egui::Sense;
use scene_style::{ColourRole, Mode, SpaceRole, ThemeKind, TypeRole};
use taffy::prelude::*;

use crate::chrome::Act;
use crate::components::{self as kit_ui, Confirmation, MenuItem};
use crate::icons::Icon;
use crate::menu::{Kind, Look, Menu, Wire, build};
use crate::settings_page::{self as page, DELETE_THEME, DELETE_THEME_TITLE, DUPLICATE_THEME, EDIT_THEME, EXPORT_THEME, THEME_ACTIONS};

fn wire(theme: &Theme, mode: Mode) -> Option<Wire> {
    let derived = app_state::look::derive(theme, mode, app_state::settings::ChartMotion::Smooth).ok()?;
    let colour = |role| derived.colour().get(role).into();
    Some(Wire { canvas: colour(ColourRole::SurfaceCanvas), side: colour(ColourRole::GlassChromeFlat), panel: colour(ColourRole::GlassPanelFlat), line: colour(ColourRole::Hairline), accent: colour(ColourRole::Accent) })
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Wires {
    light: Option<Wire>,
    dark: Option<Wire>,
}

fn wires(ctx: &egui::Context, theme: &Theme) -> Wires {
    let key = egui::Id::new(("scheme wires", format!("{:?}{:?}{:?}", theme.dark, theme.light, theme.style)));
    if let Some(held) = ctx.data(|data| data.get_temp::<Wires>(key)) {
        return held;
    }
    let made = Wires { light: wire(theme, Mode::Light), dark: wire(theme, Mode::Dark) };
    ctx.data_mut(|data| data.insert_temp(key, made));
    made
}

pub fn scheme_tiles(m: &mut Menu<'_>, settings: &Settings, out: &mut Vec<Settings>) {
    let c = m.kit.c;
    let theme = app_state::look::chosen(settings);
    let Wires { light, dark } = wires(&m.ctx(), &theme);
    let gap = m.kit.tokens.space.get(SpaceRole::Xs);
    m.row(c.settings_tile_gap, |m| {
        for (scheme, label) in [(Scheme::System, "System"), (Scheme::Light, "Light"), (Scheme::Dark, "Dark")] {
            let chosen = settings.appearance.scheme == scheme;
            let style = Style { padding: build::pad(c.settings_tile_pad, c.settings_tile_pad), ..build::grow(build::column(gap)) };
            let (response, ()) = m.hit(egui::Id::new(("colour scheme", label)), Look::Tile { selected: chosen, filled: true }, Sense::click(), style, |m, _| {
                let radius = m.kit.tokens.radius.get(c.control_radius);
                let edge = Style { padding: build::pad(c.control_stroke, c.control_stroke), ..build::column(0.0) };
                let at = m.add(edge, Kind::Plate { fill: None, line: Some((c.divider_line, 1.0)), width: c.control_stroke, radius });
                m.inside(at, |m| {
                let preview = Style { size: Size { width: auto(), height: length(c.settings_tile_height) }, align_items: AlignItems::STRETCH, ..build::row(0.0) };
                m.boxed(preview, |m| {
                    let shown: &[Option<Wire>] = match scheme {
                        Scheme::System => &[light, dark],
                        Scheme::Light => &[light],
                        Scheme::Dark => &[dark],
                    };
                    for one in shown.iter().flatten() {
                        m.add(build::grow(Style::default()), Kind::Wire(*one));
                    }
                });
                });
                m.text(label, TypeRole::Body, if chosen { c.overlay_ink } else { c.quiet_ink });
            });
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, chosen, format!("Colour Scheme: {label}")));
            if response.clicked() && !chosen {
                let mut next = settings.clone();
                next.appearance.scheme = scheme;
                out.push(next);
            }
        }
    });
}

struct Card<'a> {
    theme: &'a Theme,
    subtitle: &'a str,
    built_in: bool,
}

fn menu_id(theme: &Theme) -> egui::Id {
    egui::Id::new(("theme card menu", theme.id.clone()))
}

fn card(m: &mut Menu<'_>, card: &Card<'_>, settings: &Settings, out: &mut Vec<Settings>, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let theme = card.theme;
    let chosen = settings.appearance.theme == theme.id;
    let id = menu_id(theme);
    let ctx = m.ctx();
    let open = ctx.data(|data| data.get_temp::<bool>(id).unwrap_or(false));
    let Wires { light, dark } = wires(&ctx, theme);
    let pad = c.settings_tile_pad;
    let style = Style { padding: build::pad(pad, pad), flex_grow: 1.0, ..build::column(m.kit.tokens.space.get(SpaceRole::Xs)) };
    let mut more = None;
    let (response, ()) = m.hit(id.with("card"), Look::Tile { selected: chosen, filled: false }, Sense::click(), style, |m, response| {
        let radius = m.kit.tokens.radius.get(c.control_radius);
        let edge = Style { padding: build::pad(c.control_stroke, c.control_stroke), ..build::column(0.0) };
        let at = m.add(edge, Kind::Plate { fill: None, line: Some((c.divider_line, 1.0)), width: c.control_stroke, radius });
        m.inside(at, |m| {
            let preview = Style { size: Size { width: auto(), height: length(c.settings_theme_preview_height) }, align_items: AlignItems::STRETCH, ..build::row(0.0) };
            m.boxed(preview, |m| {
                for one in [light, dark].into_iter().flatten() {
                    m.add(build::grow(Style::default()), Kind::Wire(one));
                }
            });
        });
        m.row(m.kit.tokens.space.get(SpaceRole::Xs), |m| {
            m.boxed(Style { min_size: Size { width: length(0.0), height: auto() }, ..build::grow(build::column(0.0)) }, |m| {
                m.label(&theme.name, TypeRole::BodyStrong, c.overlay_ink, false);
                m.label(card.subtitle, TypeRole::Label, c.quiet_ink, false);
            });
            if chosen || open || response.hovered() || response.has_focus() {
                more = Some(m.ghost(id.with("more"), Icon::More, &format!("{THEME_ACTIONS}: {}", theme.name), false, c.popover_action_size, c.popover_small_icon_size));
            } else {
                m.add(build::fixed(c.popover_action_size, c.popover_action_size), Kind::Box);
            }
        });
    });
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, chosen, format!("Theme: {}", theme.name)));
    let pressed_more = more.as_ref().is_some_and(egui::Response::clicked);
    if pressed_more {
        ctx.data_mut(|data| data.insert_temp(id, !open));
        if let (false, Some(more)) = (open, more.as_ref()) {
            kit_ui::popover_open(&ctx, id.with("menu"), Some(more.id));
        }
    } else if response.clicked() && !chosen {
        let mut next = settings.clone();
        next.appearance.theme = theme.id.clone();
        out.push(next);
    }
    let Some(more) = more else { return };
    if !ctx.data(|data| data.get_temp::<bool>(id).unwrap_or(false)) {
        return;
    }
    let items: Vec<MenuItem<'_>> = if card.built_in {
        vec![MenuItem::new(DUPLICATE_THEME).icon(Icon::Copy)]
    } else {
        vec![
            MenuItem::new(EDIT_THEME).icon(Icon::Edit),
            MenuItem::new(DUPLICATE_THEME).icon(Icon::Copy),
            MenuItem::new(EXPORT_THEME).icon(Icon::Download),
            MenuItem::new(DELETE_THEME).icon(Icon::Trash).danger(true).confirm(Confirmation { title: DELETE_THEME_TITLE, detail: "", action: DELETE_THEME }),
        ]
    };
    let outcome = kit_ui::context_menu(&ctx, &m.kit, id.with("menu"), kit_ui::AnchorRect::of(more.rect), THEME_ACTIONS, &items);
    if outcome.closed || outcome.chosen.is_some() {
        ctx.data_mut(|data| data.remove::<bool>(id));
    }
    match outcome.chosen.and_then(|at| items.get(at)).map(|item| item.label) {
        Some(EDIT_THEME) => acts.push(Act::app(AppEvent::Theme(ThemeEvent::Begin { base: Some(theme.clone()), draft: theme.clone(), half: page::editing_half(&m.kit) }))),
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

pub fn columns(kit: &crate::components::Kit, room: f32, compact: bool) -> usize {
    let c = &kit.c;
    let gap = kit.tokens.space.get(SpaceRole::Sm);
    let fit = ((room + gap) / (c.settings_theme_card_min_width + gap)).floor().max(1.0) as usize;
    let most = if compact { c.settings_theme_columns_compact_count } else { c.settings_theme_columns_count };
    fit.min(most.max(1) as usize)
}

fn grid(m: &mut Menu<'_>, title: &str, cards: &[Card<'_>], settings: &Settings, (room, compact): (f32, bool), out: &mut Vec<Settings>, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    if cards.is_empty() {
        return;
    }
    let gap = m.kit.tokens.space.get(SpaceRole::Sm);
    let columns = columns(&m.kit, room, compact);
    m.column(gap, |m| {
        m.text(title, c.group_font, c.quiet_ink);
        for chunk in cards.chunks(columns) {
            m.boxed(Style { align_items: AlignItems::STRETCH, ..build::row(gap) }, |m| {
                for one in chunk {
                    m.boxed(build::grow(build::column(0.0)), |m| card(m, one, settings, out, acts));
                }
                for _ in chunk.len()..columns {
                    m.add(build::grow(Style::default()), Kind::Box);
                }
            });
        }
    });
}

pub fn library(m: &mut Menu<'_>, settings: &Settings, room: (f32, bool), out: &mut Vec<Settings>, acts: &mut Vec<Act>) {
    let gap = m.kit.tokens.space.get(SpaceRole::Sm);
    m.column(gap, |m| {
        let yours: Vec<Card<'_>> = settings.themes.iter().map(|theme| Card { theme, subtitle: page::CUSTOM, built_in: false }).collect();
        let built: Vec<(Theme, &'static scene_style::BuiltInTheme)> = app_state::look::built_ins().map(|built| (app_state::look::built_in_theme(built), built)).collect();
        let of = |kinds: &[ThemeKind]| built.iter().filter(|(_, b)| kinds.contains(&b.kind)).map(|(theme, b)| Card { theme, subtitle: b.mood, built_in: true }).collect::<Vec<_>>();
        grid(m, page::YOURS, &yours, settings, room, out, acts);
        grid(m, page::BUILT_IN_GROUP, &of(&[ThemeKind::BuiltIn, ThemeKind::Palette]), settings, room, out, acts);
        grid(m, page::SIGNATURE, &of(&[ThemeKind::Signature]), settings, room, out, acts);
    });
}

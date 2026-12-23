use app_state::app::AppEvent;
use app_state::settings::{Scheme, Settings, Theme, ThemeEvent};
use egui::Sense;
use scene_style::{Colour, ColourRole, Mode, Srgb8, SpaceRole, ThemeKind, TypeRole};
use taffy::prelude::*;

use crate::chrome::Act;
use crate::components as kit_ui;
use crate::icons::Icon;
use crate::menu::{Kind, Look, Menu, Orb, Wire, build};
use crate::settings_page::{self as page, DELETE_THEME, DELETE_THEME_TITLE};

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

pub(crate) fn scheme_tiles(m: &mut Menu<'_>, settings: &Settings, out: &mut Vec<Settings>) {
    let c = m.kit.c;
    let theme = app_state::look::chosen(settings);
    let Wires { light, dark } = wires(&m.ctx(), &theme);
    let gap = m.kit.tokens.space.get(SpaceRole::Xs);
    m.row(m.kit.tokens.space.get(SpaceRole::Sm), |m| {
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
    let have = [app_state::settings::Half::Dark, app_state::settings::Half::Light].into_iter().filter(|half| theme.has(*half)).collect::<Vec<_>>();
    if let [only] = have[..] {
        m.space(gap);
        m.wrapped(&ONE_VARIANT.replace("{have}", only.word()), TypeRole::Label, c.quiet_ink);
    }
}

pub const DUPLICATE: &str = "Duplicate Theme";
pub const EDIT: &str = "Edit Theme";
pub const COPY_JSON: &str = "Copy Theme As JSON";
pub const EXPORT: &str = "Export Theme";
pub const DELETE: &str = "Delete Theme";
pub const PASTE_HERE: &str = "Paste Theme JSON";
pub const PASTE_HINT: &str = "Click here, then press Ctrl+V.";
pub const PASTE_READY: &str = "Press Ctrl+V to paste.";
pub const DROP_HINT: &str = "You can also drop a theme file anywhere on the window.";
pub const CHOOSE_FILE: &str = "Choose A File";
pub const THEME_NOT_READ: &str = "Theme Not Read";
pub const PASTED: &str = "Pasted Theme";
pub const ONE_VARIANT: &str = "This theme has only a {have} variant, so BattlePlan stays {have} while it is chosen.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum CardAct {
    Duplicate,
    Edit,
    Copy,
    Export,
    Delete,
}

impl CardAct {
    fn label(self) -> &'static str {
        match self {
            CardAct::Duplicate => DUPLICATE,
            CardAct::Edit => EDIT,
            CardAct::Copy => COPY_JSON,
            CardAct::Export => EXPORT,
            CardAct::Delete => DELETE,
        }
    }
}

pub(crate) fn pasted(text: &str, settings: &Settings) -> Result<Theme, String> {
    let theme = app_base::theme_file::read_text(text.trim().as_bytes(), PASTED)?;
    if let Some(saved) = settings.themes.iter().find(|saved| saved.id == theme.id) {
        return Err(format!("{} “{}”; edit that one instead.", app_base::theme_file::ALREADY_SAVED, saved.name));
    }
    Ok(theme)
}

fn import_id() -> egui::Id {
    egui::Id::new("import theme popover")
}

pub fn import(m: &mut Menu<'_>, opener: &egui::Response, app: &app_state::app::App, acts: &mut Vec<Act>) {
    let ctx = m.ctx();
    let id = import_id();
    if opener.clicked() {
        kit_ui::popover_toggle(&ctx, id, Some(opener.id));
        ctx.data_mut(|data| data.remove::<String>(id.with("refused")));
    }
    if !kit_ui::popover_is_open(&ctx, id) {
        return;
    }
    let settings = app.settings().value();
    let c = m.kit.c;
    let pad = m.kit.space(SpaceRole::Lg);
    let config = kit_ui::PopoverConfig::new(id, kit_ui::AnchorRect::of(opener.rect), page::IMPORT_THEME).align(kit_ui::PopoverAlign::End).width(c.settings_import_width).padding(egui::Vec2::splat(pad)).opener(kit_ui::popover_opener(&ctx, id));
    let out = crate::menu::popover(&ctx, &m.kit, config, |m| {
        let gap = m.kit.space(SpaceRole::Md);
        m.column(gap, |m| {
            m.text(page::IMPORT_THEME, TypeRole::BodyStrong, c.overlay_ink);
            let zone = Style { size: Size { width: auto(), height: length(c.settings_import_drop_height) }, padding: build::pad(gap, gap), ..build::centred(build::column(m.kit.space(SpaceRole::Xs))) };
            let focused = ctx.memory(|memory| memory.has_focus(id.with("paste")));
            let (target, ()) = m.hit(id.with("paste"), Look::Tile { selected: focused, filled: false }, Sense::click(), zone, |m, response| {
                let ink = if response.has_focus() || response.hovered() { c.overlay_ink } else { c.quiet_ink };
                m.icon(Icon::Copy, c.empty_icon_size, ink, false);
                m.text(PASTE_HERE, TypeRole::BodyStrong, c.overlay_ink);
                m.text(if response.has_focus() { PASTE_READY } else { PASTE_HINT }, TypeRole::Label, c.quiet_ink);
            });
            target.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, PASTE_HERE));
            if target.clicked() {
                target.request_focus();
            }
            let text = target.has_focus().then(|| ctx.input(|input| input.events.iter().find_map(|event| if let egui::Event::Paste(text) = event { Some(text.clone()) } else { None }))).flatten();
            if let Some(text) = text {
                let finished = !matches!(app.theme(), app_state::settings::ThemeEditor::Closed);
                match pasted(&text, settings).and_then(|theme| if finished { Err(app_state::app::FINISH_THEME.to_owned()) } else { Ok(theme) }) {
                    Ok(theme) => {
                        acts.push(Act::app(AppEvent::Theme(ThemeEvent::Begin { base: None, draft: theme, half: page::editing_half(&m.kit) })));
                        m.scope.close();
                    }
                    Err(why) => {
                        ctx.data_mut(|data| data.insert_temp(id.with("refused"), why));
                    }
                }
            }
            if let Some(why) = ctx.data(|data| data.get_temp::<String>(id.with("refused"))) {
                let shown = chrome_controls::status::failure(THEME_NOT_READ, "", &why);
                m.status(id.with("refused status"), &shown);
            }
            if m.button_as(id.with("choose"), crate::components::Kind::Secondary, crate::components::Size::Regular, Some(Icon::Folder), CHOOSE_FILE, true).clicked() {
                acts.push(Act::PickTheme);
                m.scope.close();
            }
            m.note(DROP_HINT);
        });
    });
    if out.closed {
        kit_ui::popover_close(&ctx, id, true);
    }
}

struct Card<'a> {
    theme: &'a Theme,
    mood: Option<&'a str>,
}

fn orb(theme: &Theme, mode: Mode, share: f32, built_in: bool) -> Option<Orb> {
    let (inputs, _) = app_state::look::inputs(theme.half(app_state::look::half(mode))?, mode).ok()?;
    if !built_in {
        app_state::look::derive(theme, mode, app_state::settings::ChartMotion::Smooth).ok()?;
    }
    let toward = if mode == Mode::Dark { Srgb8::new(0, 0, 0) } else { Srgb8::new(u8::MAX, u8::MAX, u8::MAX) };
    let solid = |srgb: Srgb8| Colour::opaque(srgb).into();
    let base = inputs.canvas.mixed(toward, 1.0 - share);
    let lit = if inputs.glow.is_neutral() { inputs.glow } else { inputs.accent };
    Some(Orb { base: solid(base), glow: solid(lit), tint: solid(inputs.accent.with_hue_of(inputs.glow)), dark: mode == Mode::Dark })
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Orbs {
    light: Option<Orb>,
    dark: Option<Orb>,
}

fn orbs(ctx: &egui::Context, theme: &Theme, share: f32, built_in: bool) -> Orbs {
    let key = egui::Id::new(("theme orbs", share.to_bits(), built_in, format!("{:?}{:?}{:?}", theme.dark, theme.light, theme.style)));
    if let Some(held) = ctx.data(|data| data.get_temp::<Orbs>(key)) {
        return held;
    }
    let made = Orbs { light: orb(theme, Mode::Light, share, built_in), dark: orb(theme, Mode::Dark, share, built_in) };
    ctx.data_mut(|data| data.insert_temp(key, made));
    made
}

fn orb_slot(m: &mut Menu<'_>, shown: Option<Orb>, picked: Option<Mode>) {
    let c = m.kit.c;
    let (slot, size) = (c.settings_theme_orb_slot_size, c.settings_theme_orb_size);
    let at = m.add(build::centred(build::fixed(slot, slot)), Kind::Box);
    m.inside(at, |m| {
        if let Some(shown) = shown {
            m.add(build::fixed(size, size), Kind::Orb(shown));
        }
        let Some(mode) = picked else { return };
        let ring = Style { position: Position::Absolute, inset: taffy::Rect { left: length(0.0), right: auto(), top: length(0.0), bottom: auto() }, size: build::sq(slot, slot), ..Default::default() };
        m.add(ring, Kind::Plate { fill: None, line: Some((c.focus_line, 1.0)), width: c.settings_theme_orb_ring_stroke, radius: f32::midpoint(slot, 0.0) });
        let badge = c.settings_theme_orb_badge_size;
        let corner = slot - badge + c.settings_theme_orb_ring_stroke;
        let style = Style { position: Position::Absolute, inset: taffy::Rect { left: length(corner), right: auto(), top: length(corner), bottom: auto() }, size: build::sq(badge, badge), ..build::centred(build::row(0.0)) };
        let held = m.add(style, Kind::Plate { fill: Some((c.overlay_ground, 1.0)), line: Some((c.control_line, 1.0)), width: c.control_stroke, radius: f32::midpoint(badge, 0.0) });
        m.inside(held, |m| m.icon(if mode == Mode::Light { Icon::Sun } else { Icon::Moon }, c.popover_small_icon_size, c.overlay_ink, false));
    });
}

fn card(m: &mut Menu<'_>, card: &Card<'_>, settings: &Settings, out: &mut Vec<Settings>, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let theme = card.theme;
    let built_in = card.mood.is_some();
    let chosen = settings.appearance.theme == theme.id;
    let id = egui::Id::new(("theme card", theme.id.clone()));
    let ctx = m.ctx();
    let Orbs { light, dark } = orbs(&ctx, theme, c.settings_theme_orb_base_ratio, built_in && scene_style::live::generation() == 0);
    let pad = c.settings_theme_card_pad;
    let picked = chosen.then_some(m.kit.tokens.mode);
    let mut pressed = None;
    let mut delete = false;
    let gap = m.kit.space(SpaceRole::Md);
    let layout = if built_in { build::row(gap) } else { build::column(gap) };
    let style = Style { padding: build::pad(pad, pad), flex_grow: 1.0, ..layout };
    let (response, ()) = m.hit(id, Look::Card { selected: chosen }, Sense::click(), style, |m, _| {
        let label = build::row(gap);
        m.boxed(if built_in { build::grow(label) } else { label }, |m| {
            m.row(c.settings_theme_orb_gap, |m| {
                orb_slot(m, light, picked.filter(|mode| *mode == Mode::Light));
                orb_slot(m, dark, picked.filter(|mode| *mode == Mode::Dark));
            });
            m.boxed(build::grow(build::column(0.0)), |m| {
                m.label(&theme.name, if chosen { TypeRole::BodyStrong } else { TypeRole::Body }, c.overlay_ink, false);
                if let Some(mood) = card.mood {
                    m.label(mood, TypeRole::Label, c.overlay_quiet_ink, false);
                }
            });
        });
        m.row(m.kit.space(SpaceRole::Xs), |m| {
            if !built_in {
                m.filler();
            }
            let actions: &[(Icon, CardAct, bool)] = if built_in { &[(Icon::Copy, CardAct::Duplicate, false), (Icon::Link, CardAct::Copy, false)] } else { &[(Icon::Copy, CardAct::Duplicate, false), (Icon::Edit, CardAct::Edit, false), (Icon::Link, CardAct::Copy, false), (Icon::Upload, CardAct::Export, false), (Icon::Trash, CardAct::Delete, true)] };
            for &(icon, act, danger) in actions {
                let label = act.label();
                let button = m.icon_button(id.with(label), icon, &format!("{label}: {}", theme.name), danger, crate::components::Availability::Open);
                if act == CardAct::Delete {
                    delete = page::confirm_from(m, id.with("delete"), &button, button.clicked(), DELETE_THEME_TITLE, DELETE_THEME);
                } else if button.clicked() {
                    pressed = Some(act);
                }
            }
        });
    });
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, chosen, format!("Theme: {}", theme.name)));
    let response = m.reveal_label(response);
    match pressed {
        Some(CardAct::Edit) => acts.push(Act::app(AppEvent::Theme(ThemeEvent::Begin { base: Some(theme.clone()), draft: theme.clone(), half: page::editing_half(&m.kit) }))),
        Some(CardAct::Duplicate) => {
            let copy = page::duplicate(settings, theme);
            let mut next = settings.with_theme(copy.clone(), None);
            next.appearance.theme = copy.id;
            out.push(next);
        }
        Some(CardAct::Export) => acts.push(Act::PickExport(theme.clone())),
        Some(CardAct::Copy) => {
            if let Ok(text) = app_base::theme_file::text(theme) {
                acts.push(Act::CopyText(text));
            }
        }
        _ if delete => out.push(settings.without_theme(&theme.id)),
        _ if response.clicked() && !chosen => {
            let mut next = settings.clone();
            next.appearance.theme = theme.id.clone();
            out.push(next);
        }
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
        m.boxed(Style { padding: build::pad(m.kit.row().pad_x, 0.0), ..build::row(0.0) }, |m| m.text(title, c.group_font, c.quiet_ink));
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
    m.column(m.kit.space(SpaceRole::Lg), |m| {
        let yours: Vec<Card<'_>> = settings.themes.iter().map(|theme| Card { theme, mood: None }).collect();
        let built: Vec<(Theme, &'static scene_style::BuiltInTheme)> = app_state::look::built_ins().map(|built| (app_state::look::built_in_theme(built), built)).collect();
        let of = |kinds: &[ThemeKind]| built.iter().filter(|(_, b)| kinds.contains(&b.kind)).map(|(theme, b)| Card { theme, mood: Some(b.mood) }).collect::<Vec<_>>();
        grid(m, page::YOURS, &yours, settings, room, out, acts);
        grid(m, page::BUILT_IN_GROUP, &of(&[ThemeKind::BuiltIn, ThemeKind::Palette]), settings, room, out, acts);
        grid(m, page::SIGNATURE, &of(&[ThemeKind::Signature]), settings, room, out, acts);
    });
}

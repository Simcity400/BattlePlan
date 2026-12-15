use std::collections::BTreeMap;

use app_state::files::ImageUse;
use app_state::settings::{Icon as Chosen, IconStyle, Settings};
use egui::Sense;
use scene_style::{SpaceRole, TypeRole};
use taffy::prelude::*;

use crate::chrome::Act;
use crate::components::{self as kit_ui, AnchorRect, Kit, MenuItem, PopoverAlign, PopoverConfig};
use crate::icons::Icon;
use crate::menu::{Look, Menu, build};

pub const CHANGE_ICON: &str = "Change Icon…";
pub const CHANGE_COLOUR: &str = "Change Icon Colour…";
pub const UPLOAD_IMAGE: &str = "Use An Image…";
pub const RESET_ICON: &str = "Reset Icon";
pub const RESET_COLOUR: &str = "Reset Icon Colour";
pub const SEARCH_ICONS: &str = "Search Icons";
pub const NO_ICONS: &str = "No icons match.";
pub const IMAGE_COLOURS: &str = "An image keeps its own colours.";
pub const ICON_MENU: &str = "Icon";
pub const PICK_ICON: &str = "Choose an icon, or use an image of your own.";
pub const PICK_COLOUR: &str = "Choose the colour this icon is drawn in.";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Widget(String),
    Sidebar(String),
}

pub const MAP: &str = "map";
pub const ANALYTICS: &str = "analytics";
pub const LIBRARY: &str = "library";

pub fn page(id: &app_state::layout::PageId) -> String {
    format!("page:{}", id.0)
}

impl Target {
    fn styles<'s>(&self, settings: &'s Settings) -> &'s BTreeMap<String, IconStyle> {
        match self {
            Target::Widget(_) => &settings.widget_icons,
            Target::Sidebar(_) => &settings.sidebar_icons,
        }
    }

    fn key(&self) -> &str {
        match self {
            Target::Widget(key) | Target::Sidebar(key) => key,
        }
    }

    pub fn style(&self, settings: &Settings) -> IconStyle {
        self.styles(settings).get(self.key()).cloned().unwrap_or_default()
    }

    fn image_use(&self) -> ImageUse {
        match self {
            Target::Widget(kind) => ImageUse::WidgetIcon(kind.clone()),
            Target::Sidebar(id) => ImageUse::SidebarIcon(id.clone()),
        }
    }

    pub fn with(&self, settings: &Settings, edit: impl FnOnce(&mut IconStyle)) -> Settings {
        let mut next = settings.clone();
        let styles = match self {
            Target::Widget(_) => &mut next.widget_icons,
            Target::Sidebar(_) => &mut next.sidebar_icons,
        };
        let mut style = styles.get(self.key()).cloned().unwrap_or_default();
        edit(&mut style);
        if style == IconStyle::default() {
            styles.remove(self.key());
        } else {
            styles.insert(self.key().to_owned(), style);
        }
        next
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Drawn {
    Glyph(Icon, Option<scene_marks::Color>),
    Image(widget_core::art::Art),
}

pub fn drawn(style: &IconStyle, default: Icon) -> Drawn {
    match &style.icon {
        Some(Chosen::Image(name)) => Drawn::Image(app_base::art::stored(name, name)),
        other => {
            let icon = match other {
                Some(Chosen::Named(name)) => Icon::from_name(name).unwrap_or(default),
                _ => default,
            };
            Drawn::Glyph(icon, style.colour.as_deref().and_then(|colour| app_state::look::parse_colour(colour).ok()).map(Into::into))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Icon,
    Colour,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Icon,
    Colour,
    Image,
    Reset,
}

pub fn entries(settings: &Settings, target: &Target) -> Vec<(Choice, MenuItem<'static>)> {
    let style = target.style(settings);
    let image = matches!(style.icon, Some(Chosen::Image(_)));
    let mut entries = vec![(Choice::Icon, MenuItem::new(CHANGE_ICON).icon(Icon::Image)), (Choice::Image, MenuItem::new(UPLOAD_IMAGE).icon(Icon::Upload))];
    if !image {
        entries.push((Choice::Colour, MenuItem::new(CHANGE_COLOUR).icon(Icon::Palette)));
    }
    if style != IconStyle::default() {
        entries.push((Choice::Reset, MenuItem::new(RESET_ICON).icon(Icon::Undo)));
    }
    entries
}

#[derive(Clone, Debug)]
struct Editing {
    target: Target,
    part: Part,
    anchor: egui::Rect,
    label: String,
}

fn id() -> egui::Id {
    egui::Id::new("icon style popover")
}

pub fn choose(ctx: &egui::Context, settings: &Settings, (target, label): (Target, &str), anchor: egui::Rect, choice: Choice, acts: &mut Vec<Act>) {
    match choice {
        Choice::Icon | Choice::Colour => {
            let part = if choice == Choice::Icon { Part::Icon } else { Part::Colour };
            ctx.data_mut(|data| data.insert_temp(id(), Editing { target, part, anchor, label: label.to_owned() }));
            kit_ui::popover_open(ctx, id(), None);
        }
        Choice::Image => acts.push(Act::PickImage(target.image_use())),
        Choice::Reset => crate::settings_page::change(acts, target.with(settings, |style| *style = IconStyle::default())),
    }
}

pub fn popover(ctx: &egui::Context, kit: &Kit, settings: &Settings, acts: &mut Vec<Act>) {
    if !kit_ui::popover_is_open(ctx, id()) {
        return;
    }
    let Some(editing) = ctx.data(|data| data.get_temp::<Editing>(id())) else {
        kit_ui::popover_close(ctx, id(), false);
        return;
    };
    let c = kit.c;
    let style = editing.target.style(settings);
    let title = format!("{}: {ICON_MENU}", editing.label);
    let pad = kit.space(SpaceRole::Lg);
    let config = PopoverConfig::new(id(), AnchorRect::of(editing.anchor), &title).align(PopoverAlign::Start).width(c.icon_picker_width).padding(egui::Vec2::splat(pad)).opener(kit_ui::popover_opener(ctx, id()));
    let out = crate::menu::popover(ctx, kit, config, |m| {
        let gap = m.kit.space(SpaceRole::Md);
        m.column(gap, |m| {
            m.column(m.kit.space(SpaceRole::Hair), |m| {
                m.text(&editing.label, TypeRole::BodyStrong, c.overlay_ink);
                m.note(match editing.part {
                    Part::Icon => PICK_ICON,
                    Part::Colour => PICK_COLOUR,
                });
            });
            match editing.part {
                Part::Icon => icons(m, &editing.target, (settings, &style), acts),
                Part::Colour => colour(m, &editing.target, (settings, &style), acts),
            }
        });
    });
    if out.closed {
        kit_ui::popover_close(ctx, id(), true);
    }
}

fn icons(m: &mut Menu<'_>, target: &Target, (settings, style): (&Settings, &IconStyle), acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let ctx = m.ctx();
    let query_id = id().with("query");
    let mut query = ctx.data(|data| data.get_temp::<String>(query_id)).unwrap_or_default();
    m.field(query_id.with("field"), &mut query, SEARCH_ICONS, SEARCH_ICONS, Some(Icon::Search));
    ctx.data_mut(|data| data.insert_temp(query_id, query.clone()));
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let shown: Vec<Icon> = Icon::ALL.iter().copied().filter(|icon| words.iter().all(|word| icon.name().replace('-', " ").contains(word.as_str()))).collect();
    let current = match &style.icon {
        Some(Chosen::Named(name)) => Icon::from_name(name),
        _ => None,
    };
    let gap = m.kit.space(SpaceRole::Xs);
    let pad = m.kit.space(SpaceRole::Lg);
    let inner = c.icon_picker_width - pad - pad - gap;
    let columns = ((inner + gap) / (c.icon_picker_cell_size + gap)).floor().max(1.0);
    let cell = ((inner - gap * (columns - 1.0)) / columns).floor();
    let columns = columns as usize;
    let mut picked = None;
    m.scroll(id().with("grid"), c.icon_picker_grid_height, |m| {
        m.boxed(Style { padding: taffy::Rect { left: length(0.0), right: length(gap), top: length(0.0), bottom: length(0.0) }, ..build::column(gap) }, |m| {
        if shown.is_empty() {
            m.text(NO_ICONS, TypeRole::Label, c.quiet_ink);
        }
        for row in shown.chunks(columns) {
            m.row(gap, |m| {
                for icon in row {
                    let selected = current == Some(*icon);
                    let label = icon_label(*icon);
                    let (response, ()) = m.hit(id().with(("icon", icon.name())), Look::Tile { selected, filled: false }, Sense::click(), Style { size: build::sq(cell, cell), flex_shrink: 0.0, ..build::centred(build::row(0.0)) }, |m, _| {
                        m.icon(*icon, c.icon_picker_glyph_size, c.overlay_ink, false);
                    });
                    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, selected, label.as_str()));
                    if kit_ui::on_hover_tooltip(response, &m.kit, &label, true).clicked() {
                        picked = Some(*icon);
                    }
                }
            });
        }
        });
    });
    if let Some(icon) = picked {
        crate::settings_page::change(acts, target.with(settings, |style| style.icon = Some(Chosen::Named(icon.name().to_owned()))));
    }
    m.separator();
    m.boxed(Style { justify_content: JustifyContent::SPACE_BETWEEN, ..build::row(gap) }, |m| {
        if style.icon.is_some() {
            if m.button_as(id().with("reset icon"), crate::components::Kind::Quiet, crate::components::Size::Small, Some(Icon::Undo), RESET_ICON, true).clicked() {
                crate::settings_page::change(acts, target.with(settings, |style| style.icon = None));
            }
        } else {
            m.filler();
        }
        if m.button_as(id().with("image"), crate::components::Kind::Secondary, crate::components::Size::Small, Some(Icon::Upload), UPLOAD_IMAGE, true).clicked() {
            acts.push(Act::PickImage(target.image_use()));
        }
    });
}

fn colour(m: &mut Menu<'_>, target: &Target, (settings, style): (&Settings, &IconStyle), acts: &mut Vec<Act>) {
    let c = m.kit.c;
    if matches!(style.icon, Some(Chosen::Image(_))) {
        m.text(IMAGE_COLOURS, TypeRole::Label, c.quiet_ink);
        return;
    }
    let current = style.colour.as_deref().and_then(|colour| app_state::look::parse_colour(colour).ok()).unwrap_or_else(|| m.kit.tokens.colour(c.shell_quiet_ink));
    if let Some(chosen) = crate::theme_editor::colour_picker(m, id().with("picker"), Some(current)) {
        crate::settings_page::change(acts, target.with(settings, |style| style.colour = Some(app_state::look::colour_text(chosen))));
    }
    if style.colour.is_some() {
        let gap = m.kit.space(SpaceRole::Xs);
        m.boxed(Style { justify_content: JustifyContent::FLEX_END, ..build::row(gap) }, |m| {
            if m.button_as(id().with("reset colour"), crate::components::Kind::Quiet, crate::components::Size::Small, Some(Icon::Undo), RESET_COLOUR, true).clicked() {
                crate::settings_page::change(acts, target.with(settings, |style| style.colour = None));
            }
        });
    }
}

fn icon_label(icon: Icon) -> String {
    icon.name().split('-').map(|word| word.chars().next().map(|first| first.to_uppercase().chain(word.chars().skip(1)).collect::<String>()).unwrap_or_default()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_icon_style_left_empty_is_removed_and_an_image_draws_as_stored_art() {
        let settings = Settings::default();
        let target = Target::Sidebar(MAP.into());
        let styled = target.with(&settings, |style| {
            style.icon = Some(Chosen::Named("globe".into()));
            style.colour = Some("#336699".into());
        });
        assert_eq!(drawn(&target.style(&styled), Icon::Map), Drawn::Glyph(Icon::Globe, Some(scene_marks::Color::rgba(0x33, 0x66, 0x99, 255))));
        let reset = target.with(&styled, |style| *style = IconStyle::default());
        assert!(reset.sidebar_icons.is_empty(), "a reset style leaves no entry behind");
        let unknown = target.with(&settings, |style| style.icon = Some(Chosen::Named("not-an-icon".into())));
        assert_eq!(drawn(&target.style(&unknown), Icon::Map), Drawn::Glyph(Icon::Map, None), "an icon this build doesn't have falls back to the default");
        let image = Target::Widget("bars".into()).with(&settings, |style| style.icon = Some(Chosen::Image("abc.png".into())));
        assert_eq!(drawn(&image.widget_icons["bars"], Icon::Grid), Drawn::Image(app_base::art::stored("abc.png", "abc.png")));
        assert!(!entries(&image, &Target::Widget("bars".into())).iter().any(|(choice, _)| *choice == Choice::Colour), "an image keeps its own colours");
    }
}

use scene_marks::{Rect, TextMeasure};
use scene_style::{ChromeStyle, RadiusRole, StrokeRole, Tokens, TypeRole};
use taffy::prelude::*;
use widget_core::art::Art;
use widget_core::icons::Icon;

use super::{Ctl, Enter, Lead, LibLine, Model, Scroll, Tool};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Face {
    Plain,
    Strong,
    Tint,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hover {
    None,
    Glow,
    Fill,
    Close,
    Lift { raise: bool, shadow: bool },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Skin {
    pub glass: Option<Face>,
    pub hover: Hover,
    pub press: bool,
    pub radius: f32,
}

impl Skin {
    const fn plain(hover: Hover, radius: f32) -> Skin {
        Skin { glass: None, hover, press: false, radius }
    }

    const fn glass(face: Face, hover: Hover, radius: f32) -> Skin {
        Skin { glass: Some(face), hover, press: true, radius }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ink {
    Text,
    Quiet,
    Faint,
    Tint,
    Danger,
    Notice(crate::components::Severity),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Zone {
    Side,
    Bar,
    Caption,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
    Search,
    Update,
    Rename(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Region {
    Side,
    Bar,
    Main,
    Pages,
    Library,
    BarRow,
    BarLeft,
    BarRight,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Box,
    Region(Region),
    Text { text: String, role: TypeRole, ink: Ink },
    Icon { icon: Icon, ink: Ink, turn: bool },
    Art { art: Art, medal: bool },
    Brand(Option<scene_marks::ArtId>),
    Rule,
    Pill { text: String },
    Control(Ctl, Skin),
    Joined,
    Split,
    Dot(super::Dot),
    Slot(Slot),
    Hidden(Ctl),
    Slider,
    Timeline,
    Spinner,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub kind: Kind,
    pub rect: Rect,
    pub zone: Zone,
    pub owner: Option<usize>,
    pub parent: Option<usize>,
    pub clip: Option<Rect>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Laid {
    pub items: Vec<Placed>,
    pub size: (f32, f32),
    pub side: Option<Rect>,
    pub bar: Rect,
    pub line: Option<Rect>,
    pub main: Rect,
    pub rule: Option<Rect>,
    pub edge: Option<Rect>,
    pub pages: Option<(Rect, f32)>,
    pub library: Option<(Rect, f32)>,
    pub folded: Vec<Tool>,
    pub aircraft_folded: bool,
    pub peeking: bool,
}

impl Laid {
    pub fn controls(&self) -> impl DoubleEndedIterator<Item = (usize, Ctl, Skin, Rect, Option<Rect>)> + '_ {
        self.items.iter().enumerate().filter_map(|(at, placed)| match placed.kind {
            Kind::Control(ctl, skin) => Some((at, ctl, skin, placed.rect, placed.clip)),
            _ => None,
        })
    }

    pub fn find(&self, ctl: Ctl) -> Option<&Placed> {
        self.items.iter().find(|placed| matches!(placed.kind, Kind::Control(at, _) if at == ctl))
    }

    pub fn rect_of(&self, ctl: Ctl) -> Option<Rect> {
        self.find(ctl).map(|placed| match placed.clip {
            Some(clip) => intersect(placed.rect, clip),
            None => placed.rect,
        })
    }

    pub fn slot(&self, slot: Slot) -> Option<Rect> {
        self.items.iter().find(|placed| placed.kind == Kind::Slot(slot)).map(|placed| placed.rect)
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Ctl> {
        self.controls().rev().find(|&(_, _, skin, rect, clip)| clip.is_none_or(|clip| super::contains(clip, x, y)) && inside(rect, skin.radius, x, y)).map(|(_, ctl, ..)| ctl)
    }
}

const CAPTIONS: usize = [Ctl::Minimise, Ctl::Maximise, Ctl::CloseWindow].len();

pub fn intersect(a: Rect, b: Rect) -> Rect {
    Rect::new(a.x0.max(b.x0), a.y0.max(b.y0), a.x1.min(b.x1).max(a.x0.max(b.x0)), a.y1.min(b.y1).max(a.y0.max(b.y0)))
}

pub fn inside(rect: Rect, radius: f32, x: f32, y: f32) -> bool {
    let radius = radius.min(super::half(rect.width().min(rect.height()))).max(0.0);
    let c = rect.centre();
    let (qx, qy) = ((x - c.x).abs() - (super::half(rect.width()) - radius), (y - c.y).abs() - (super::half(rect.height()) - radius));
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius <= 0.0
}

struct El {
    style: Style,
    kind: Kind,
    zone: Option<Zone>,
    children: Vec<El>,
}

fn el(style: Style, kind: Kind, children: Vec<El>) -> El {
    El { style, kind, zone: None, children }
}

fn zoned(mut e: El, zone: Zone) -> El {
    e.zone = Some(zone);
    e
}

fn sq(w: f32, h: f32) -> Size<Dimension> {
    Size { width: length(w), height: length(h) }
}

fn tall(h: f32) -> Size<Dimension> {
    Size { width: auto(), height: length(h) }
}

fn pad(l: f32, r: f32, t: f32, b: f32) -> taffy::Rect<LengthPercentage> {
    taffy::Rect { left: length(l), right: length(r), top: length(t), bottom: length(b) }
}

fn edge(l: f32, r: f32, t: f32, b: f32) -> taffy::Rect<LengthPercentageAuto> {
    taffy::Rect { left: length(l), right: length(r), top: length(t), bottom: length(b) }
}

fn push_right() -> taffy::Rect<LengthPercentageAuto> {
    taffy::Rect { left: auto(), right: length(0.0), top: length(0.0), bottom: length(0.0) }
}

fn row(gap: f32) -> Style {
    Style { display: Display::Flex, flex_direction: FlexDirection::Row, align_items: AlignItems::CENTER, gap: Size { width: length(gap), height: length(0.0) }, flex_shrink: 0.0, ..Default::default() }
}

fn column(gap: f32) -> Style {
    Style { display: Display::Flex, flex_direction: FlexDirection::Column, gap: Size { width: length(0.0), height: length(gap) }, flex_shrink: 0.0, ..Default::default() }
}

fn centred(w: f32, h: f32) -> Style {
    Style { display: Display::Flex, align_items: AlignItems::CENTER, justify_content: JustifyContent::CENTER, size: sq(w, h), flex_shrink: 0.0, ..Default::default() }
}

fn grow() -> Style {
    Style { flex_grow: 1.0, flex_shrink: 1.0, flex_basis: length(0.0), min_size: Size { width: length(0.0), height: auto() }, ..Default::default() }
}

struct Builder<'a> {
    tokens: &'a Tokens,
    c: &'a ChromeStyle,
    text: &'a dyn TextMeasure,
    squeezed: bool,
}

impl Builder<'_> {
    fn hairline(&self) -> f32 {
        self.tokens.stroke.get(StrokeRole::Hairline)
    }

    fn line_height(&self, role: TypeRole) -> f32 {
        self.tokens.type_scale.get(role).line_height
    }

    fn width(&self, text: &str, role: TypeRole) -> f32 {
        self.text.width(text, &self.tokens.type_scale.get(role)).ceil()
    }

    fn round(&self, size: f32) -> f32 {
        self.tokens.radius.get(RadiusRole::Round).min(super::half(size))
    }

    fn text(&self, text: &str, role: TypeRole, ink: Ink) -> El {
        let style = Style { size: sq(self.width(text, role), self.line_height(role)), flex_shrink: 0.0, ..Default::default() };
        el(style, Kind::Text { text: text.to_owned(), role, ink }, vec![])
    }

    fn fill_text(&self, text: &str, role: TypeRole, ink: Ink) -> El {
        let style = Style { size: sq(self.width(text, role), self.line_height(role)), flex_shrink: 1.0, min_size: Size { width: length(0.0), height: auto() }, ..Default::default() };
        el(style, Kind::Text { text: text.to_owned(), role, ink }, vec![])
    }

    fn icon(&self, icon: Icon, size: f32, ink: Ink) -> El {
        el(Style { size: sq(size, size), flex_shrink: 0.0, ..Default::default() }, Kind::Icon { icon, ink, turn: false }, vec![])
    }

    fn chevron(&self, turn: bool) -> El {
        let size = self.c.side_chev_size;
        el(Style { size: sq(size, size), flex_shrink: 0.0, ..Default::default() }, Kind::Icon { icon: Icon::ChevronDown, ink: Ink::Faint, turn }, vec![])
    }

    fn pill(&self, count: &str) -> El {
        let c = self.c;
        let style = Style {
            display: Display::Flex,
            align_items: AlignItems::CENTER,
            justify_content: JustifyContent::CENTER,
            min_size: Size { width: length(c.side_pill_min_width), height: auto() },
            size: tall(c.side_pill_height),
            padding: pad(c.side_pill_pad_x, c.side_pill_pad_x, 0.0, 0.0),
            margin: push_right(),
            flex_shrink: 0.0,
            ..Default::default()
        };
        el(style, Kind::Pill { text: count.to_owned() }, vec![self.text(count, self.c.side_pill_font, Ink::Faint)])
    }

    fn flag(&self, art: &Art) -> El {
        el(Style { size: sq(self.c.side_flag_width, self.c.side_flag_height), flex_shrink: 0.0, ..Default::default() }, Kind::Art { art: art.clone(), medal: false }, vec![])
    }

    fn ghost(&self, ctl: Ctl, size: f32, round: bool, icon: Icon, glyph: f32) -> El {
        self.inked_ghost(ctl, size, round, (icon, Ink::Quiet), glyph)
    }

    fn inked_ghost(&self, ctl: Ctl, size: f32, round: bool, (icon, ink): (Icon, Ink), glyph: f32) -> El {
        let skin = Skin::plain(Hover::Fill, if round { self.round(size) } else { self.c.bar_ghost_radius });
        el(centred(size, size), Kind::Control(ctl, skin), vec![self.icon(icon, glyph, ink)])
    }

    fn nav(&self, ctl: Ctl, icon: Icon, label: &str, current: bool, child: bool, extra: Vec<El>) -> El {
        let c = self.c;
        let (height, glyph, role) = match (child, current) {
            (true, true) => (c.nav_child_height, c.nav_child_icon_size, c.nav_child_current_font),
            (true, false) => (c.nav_child_height, c.nav_child_icon_size, c.nav_child_font),
            (false, true) => (c.nav_parent_height, c.nav_parent_icon_size, c.nav_parent_current_font),
            (false, false) => (c.nav_parent_height, c.nav_parent_icon_size, c.nav_parent_font),
        };
        let ink = if current { Ink::Tint } else { Ink::Quiet };
        let mut kids = vec![self.icon(icon, glyph, ink), self.fill_text(label, role, if current { Ink::Tint } else { Ink::Text })];
        kids.extend(extra);
        let skin = if current { Skin::glass(Face::Tint, Hover::None, c.nav_item_radius) } else { Skin::plain(Hover::Glow, c.nav_item_radius) };
        el(Style { size: tall(height), padding: pad(c.nav_item_pad_left, c.nav_item_pad_right, 0.0, 0.0), ..row(c.nav_item_gap) }, Kind::Control(ctl, skin), kids)
    }

    fn library_row(&self, at: usize, entry: &super::Row) -> El {
        let c = self.c;
        let lead = match &entry.lead {
            Lead::Flag(art) => self.flag(art),
            Lead::Icon(icon) => el(Style { size: sq(c.side_flag_width, c.side_flag_height), ..centred(c.side_flag_width, c.side_flag_height) }, Kind::Box, vec![self.icon(*icon, c.nav_child_icon_size, Ink::Quiet)]),
        };
        let role = if entry.current { c.nav_child_current_font } else { c.nav_child_font };
        let mut kids = vec![lead];
        if entry.renaming {
            kids.push(el(Style { size: tall(c.lib_row_height), ..grow() }, Kind::Slot(super::layout::Slot::Rename(at)), vec![]));
        } else {
            kids.push(self.fill_text(&entry.title, role, Ink::Text));
        }
        let action = |ctl: Ctl, icon: Icon| {
            let mut ghost = self.ghost(ctl, c.lib_add_size, true, icon, c.lib_add_glyph_size);
            ghost.kind = Kind::Hidden(ctl);
            ghost
        };
        let mut trailing = Vec::new();
        if entry.retry.is_some() {
            trailing.push(action(Ctl::Retry(at), Icon::Refresh));
        }
        if entry.close.is_some() {
            trailing.push(action(Ctl::Close(at), Icon::Close));
        }
        if !trailing.is_empty() {
            kids.push(el(Style { margin: push_right(), ..row(0.0) }, Kind::Box, trailing));
        }
        let skin = if entry.current { Skin::glass(Face::Strong, Hover::None, c.lib_row_radius) } else { Skin::plain(Hover::Glow, c.lib_row_radius) };
        el(Style { size: tall(c.lib_row_height), padding: pad(c.lib_row_pad_left, c.lib_row_pad_right, 0.0, 0.0), ..row(c.lib_row_gap) }, Kind::Control(Ctl::Line(at), skin), kids)
    }

    fn library_line(&self, at: usize, line: &LibLine) -> El {
        let c = self.c;
        match line {
            LibLine::Row(row) => self.library_row(at, row),
            LibLine::Note(text) => el(
                Style { size: tall(c.lib_row_height), padding: pad(c.lib_row_pad_left, c.lib_row_pad_right, 0.0, 0.0), ..row(0.0) },
                Kind::Control(Ctl::Line(at), Skin::plain(Hover::None, c.lib_row_radius)),
                vec![self.fill_text(text, c.side_caption_font, Ink::Faint)],
            ),
            LibLine::Action(label, enter) => {
                let icon = match enter {
                    Enter::PickFolder | Enter::Setup => Icon::Folder,
                    Enter::Retry | Enter::Refresh | Enter::EditsRetry => Icon::Refresh,
                    Enter::EditsDismiss => Icon::Close,
                    Enter::More => Icon::ChevronDown,
                    Enter::Show(_) | Enter::Open(_) => Icon::File,
                };
                let kids = vec![
                    el(centred(c.side_flag_width, c.side_flag_height), Kind::Box, vec![self.icon(icon, c.nav_child_icon_size, Ink::Quiet)]),
                    self.fill_text(label, c.nav_child_font, Ink::Quiet),
                ];
                el(Style { size: tall(c.lib_row_height), padding: pad(c.lib_row_pad_left, c.lib_row_pad_right, 0.0, 0.0), ..row(c.lib_row_gap) }, Kind::Control(Ctl::Line(at), Skin::plain(Hover::Glow, c.lib_row_radius)), kids)
            }
        }
    }

    fn sidebar(&self, side: &super::Side, brand: Option<scene_marks::ArtId>) -> (El, f32, f32) {
        let c = self.c;
        let brand = el(
            Style { size: tall(c.side_brand_height), padding: pad(c.side_brand_pad_left, 0.0, 0.0, 0.0), ..row(c.side_brand_gap) },
            Kind::Box,
            vec![el(centred(c.side_brand_tile_size, c.side_brand_tile_size), Kind::Brand(brand), vec![]), self.text(crate::chrome::app_name(), c.side_brand_font, Ink::Text)],
        );
        let mut kids = vec![brand];
        if let Some(chip) = &side.campaign {
            let title = el(Style { max_size: Size { width: percent(1.0), height: auto() }, ..row(c.side_title_gap) }, Kind::Box, vec![self.fill_text(&chip.title, c.side_campaign_font, Ink::Text), self.chevron(false)]);
            let mut words = vec![title];
            if let Some(mods) = &chip.mods {
                words.push(self.text(mods, c.side_caption_font, Ink::Faint));
            }
            let medal = match &chip.flag {
                Some(art) => el(Style { size: sq(c.side_medal_size, c.side_medal_size), flex_shrink: 0.0, ..Default::default() }, Kind::Art { art: art.clone(), medal: true }, vec![]),
                None => el(centred(c.side_medal_size, c.side_medal_size), Kind::Box, vec![self.icon(Icon::Flag, c.nav_parent_icon_size, Ink::Quiet)]),
            };
            kids.push(el(
                Style { margin: edge(0.0, 0.0, c.side_campaign_margin_top, c.side_campaign_margin_bottom), ..row(c.side_campaign_gap) },
                Kind::Control(Ctl::Campaign, Skin::plain(Hover::None, super::half(c.side_medal_size))),
                vec![medal, el(Style { ..column(0.0) }.grown(), Kind::Box, words)],
            ));
        } else {
            kids.push(el(Style { size: tall(c.side_campaign_margin_bottom), ..Default::default() }, Kind::Box, vec![]));
        }
        kids.push(el(
            Style { size: tall(self.hairline()), margin: edge(-c.side_pad_left, self.hairline() - c.side_pad_right, 0.0, c.side_rule_margin_bottom), flex_shrink: 0.0, ..Default::default() },
            Kind::Rule,
            vec![],
        ));
        let mut pages_content = 0.0;
        let library_content;
        {
            let mut nav = vec![self.nav(Ctl::Map, Icon::Map, crate::chrome::CAMPAIGN_MAP, side.map_current, false, vec![])];
            nav.push(el(
                Style { size: tall(self.hairline()), margin: edge(c.side_sep_margin_x, c.side_sep_margin_x, c.side_sep_margin_y, c.side_sep_margin_y), flex_shrink: 0.0, ..Default::default() },
                Kind::Rule,
                vec![],
            ));
            let add = el(centred(c.lib_add_size, c.lib_add_size), Kind::Control(Ctl::AddPage, Skin::plain(Hover::Fill, c.lib_add_radius)), vec![self.icon(Icon::Plus, c.lib_add_glyph_size, Ink::Faint)]);
            let trailing = el(Style { margin: push_right(), ..row(0.0) }, Kind::Box, vec![add, self.chevron(!side.analytics_open)]);
            nav.push(self.nav(Ctl::Analytics, Icon::Grid, crate::chrome::ANALYTICS, false, false, vec![trailing]));
            if side.analytics_open && !side.pages.is_empty() {
                pages_content = side.pages.len() as f32 * (c.nav_child_height + c.side_nav_gap) - c.side_nav_gap + c.nav_children_pad_top + c.nav_children_pad_bottom;
                nav.push(el(
                    Style { flex_basis: length(pages_content), flex_shrink: 1.0, min_size: Size { width: auto(), height: length(if self.squeezed { 0.0 } else { c.nav_child_height.min(pages_content) }) }, ..Default::default() },
                    Kind::Region(Region::Pages),
                    vec![],
                ));
            }
            let pages_min = if pages_content > 0.0 && !self.squeezed { c.nav_child_height.min(pages_content) } else { 0.0 };
            let nav_min = c.nav_parent_height + c.nav_parent_height + self.hairline() + c.side_sep_margin_y + c.side_sep_margin_y + (nav.len() - 1) as f32 * c.side_nav_gap + pages_min;
            kids.push(el(Style { flex_shrink: 1.0, min_size: Size { width: auto(), height: length(nav_min) }, ..column(c.side_nav_gap) }, Kind::Box, nav));
            kids.push(el(Style { flex_grow: 1.0, ..Default::default() }, Kind::Box, vec![]));
            let add = el(centred(c.lib_add_size, c.lib_add_size), Kind::Control(Ctl::AddRecording, Skin::glass(Face::Plain, Hover::Lift { raise: true, shadow: true }, c.lib_add_radius)), vec![self.icon(Icon::Plus, c.lib_add_glyph_size, Ink::Faint)]);
            let head = el(
                Style { justify_content: JustifyContent::SPACE_BETWEEN, size: tall(c.lib_head_height), padding: pad(c.lib_head_pad_x, c.lib_head_pad_x, 0.0, c.lib_head_pad_bottom), ..row(0.0) },
                Kind::Box,
                vec![self.text(crate::chrome::LIBRARY, c.lib_head_font, Ink::Faint), add],
            );
            let search = el(
                Style { size: tall(c.lib_search_height), padding: pad(c.lib_row_pad_left, c.lib_row_pad_right, 0.0, 0.0), margin: edge(0.0, 0.0, 0.0, c.lib_search_gap), ..row(c.lib_row_gap) },
                Kind::Control(Ctl::Search, Skin::plain(Hover::None, c.lib_row_radius)),
                vec![
                    el(centred(c.side_flag_width, c.side_flag_height), Kind::Box, vec![self.icon(Icon::Search, c.nav_child_icon_size, Ink::Faint)]),
                    el(Style { size: tall(c.lib_search_height), ..grow() }, Kind::Slot(Slot::Search), vec![]),
                ],
            );
            library_content = side.library.len() as f32 * (c.lib_row_height + c.lib_list_gap) - c.lib_list_gap;
            let list_min = if self.squeezed { 0.0 } else { (c.lib_kept_rows_count as f32 * (c.lib_row_height + c.lib_list_gap) - c.lib_list_gap).min(library_content.max(0.0)) };
            let library_min = c.lib_pad_top + c.lib_head_height + c.lib_search_height + c.lib_search_gap + c.lib_list_gap + c.lib_list_gap + list_min;
            let list = el(
                Style { flex_basis: length(library_content.max(0.0)), flex_shrink: 1.0, min_size: Size { width: auto(), height: length(list_min) }, ..Default::default() },
                Kind::Region(Region::Library),
                vec![],
            );
            kids.push(el(Style { padding: pad(0.0, 0.0, c.lib_pad_top, 0.0), flex_shrink: 1.0, min_size: Size { width: auto(), height: length(library_min) }, ..column(c.lib_list_gap) }, Kind::Box, vec![head, search, list]));
        }
        let mut foot = vec![self.nav(Ctl::Settings, Icon::Sliders, crate::chrome::SETTINGS, side.settings_current, false, vec![])];
        foot[0].style.flex_grow = 1.0;
        if side.update {
            foot.push(el(Style { size: sq(c.gear_size, c.gear_size), flex_shrink: 0.0, ..Default::default() }, Kind::Slot(Slot::Update), vec![]));
        }
        kids.push(el(Style { padding: pad(0.0, 0.0, c.side_foot_pad_top, 0.0), ..row(c.side_nav_gap) }, Kind::Box, foot));
        let side_el = el(
            Style { size: Size { width: length(side.width), height: percent(1.0) }, padding: pad(c.side_pad_left, c.side_pad_right, c.side_pad_top, c.side_pad_bottom), flex_shrink: 0.0, ..column(0.0) },
            Kind::Region(Region::Side),
            kids,
        );
        (zoned(side_el, Zone::Side), pages_content, library_content)
    }

    fn bar(&self, model: &Model, fold: Fold) -> El {
        let c = self.c;
        let bar = &model.bar;
        let collapse = self.ghost(Ctl::Collapse, c.bar_ghost_size, false, Icon::Sidebar, c.bar_ghost_glyph_size);
        let mut left = vec![collapse];
        if let Some((first, last)) = &bar.breadcrumb {
            left.push(self.text(first, c.bar_chip_font, Ink::Quiet));
            left.push(self.chevron(true));
            left.push(self.text(last, c.bar_chip_font, Ink::Text));
        }
        if let Some(chip) = &bar.country {
            let mut kids = Vec::new();
            if let Some(flag) = &chip.flag {
                kids.push(self.flag(flag));
            }
            kids.push(self.fill_text(&chip.title, c.bar_chip_font, Ink::Text));
            if let Some(note) = &chip.note {
                kids.push(self.text(note, c.side_caption_font, Ink::Faint));
            }
            kids.push(self.chevron(false));
            left.push(self.chip(Ctl::Country, kids));
        }
        if let Some(history) = &bar.history {
            left.push(self.chip(Ctl::History, vec![self.icon(Icon::History, c.bar_zoom_glyph_size, Ink::Quiet), self.fill_text(history, c.bar_chip_font, Ink::Text), self.chevron(false)]));
        }
        let left = el(Style { ..row(c.bar_left_gap) }.grown(), Kind::Region(Region::BarLeft), left);
        let mut kids = vec![left];
        if let Some(transport) = &bar.transport {
            let play_icon = if transport.playing { Icon::Pause } else { Icon::Play };
            let play = el(centred(c.bar_play_size, c.bar_play_size), Kind::Control(Ctl::Play, Skin::glass(Face::Tint, Hover::Lift { raise: false, shadow: false }, self.round(c.bar_play_size))), vec![self.icon(play_icon, c.bar_play_glyph_size, Ink::Tint)]);
            let sep = el(Style { size: sq(self.hairline(), c.bar_sep_height), margin: edge(c.bar_sep_margin_left, c.bar_sep_margin_right, 0.0, 0.0), flex_shrink: 0.0, ..Default::default() }, Kind::Rule, vec![]);
            let speed_text = el(
                Style { size: sq(self.width(&transport.speed, c.bar_speed_font).max(c.bar_speed_min_width), self.line_height(c.bar_speed_font)), flex_shrink: 0.0, ..Default::default() },
                Kind::Text { text: transport.speed.clone(), role: c.bar_speed_font, ink: Ink::Text },
                vec![],
            );
            let speed = el(
                Style { size: tall(c.bar_speed_height), padding: pad(c.bar_speed_pad_left, c.bar_speed_pad_right, 0.0, 0.0), ..row(c.bar_speed_gap) },
                Kind::Control(Ctl::Speed, Skin::plain(Hover::Fill, c.bar_speed_radius)),
                vec![speed_text, self.chevron(false)],
            );
            kids.push(el(Style { size: tall(c.bar_joined_height), padding: pad(c.bar_joined_pad, c.bar_joined_pad, c.bar_joined_pad, c.bar_joined_pad), ..row(c.bar_joined_gap) }, Kind::Joined, vec![play, sep, speed]));
        }
        let mut right = Vec::new();
        if bar.map_loading.is_some() {
            let spinner = el(Style { size: sq(c.bar_zoom_glyph_size, c.bar_zoom_glyph_size), flex_shrink: 0.0, ..Default::default() }, Kind::Spinner, vec![]);
            let mut chip = self.chip(Ctl::MapLoading, vec![spinner, self.fill_text(crate::map::LOADING_MAP, c.bar_chip_font, Ink::Text)]);
            chip.style.flex_shrink = 0.0;
            right.push(chip);
        }
        let list = bar.tools.as_ref().map(super::Tools::list).unwrap_or_default();
        let keep = list.len() - fold.tools.min(list.len());
        for (at, &tool) in list[..keep].iter().enumerate() {
            if at > 0 && list[at - 1].group() != tool.group() {
                right.push(el(Style { size: sq(self.hairline(), c.bar_sep_height), flex_shrink: 0.0, ..Default::default() }, Kind::Rule, vec![]));
            }
            let icon = match tool {
                Tool::Mute if bar.tools.as_ref().is_some_and(|tools| tools.muted == Some(true)) => Icon::VolumeOff,
                _ => super::tool_icon(tool),
            };
            right.push(self.ghost(Ctl::Tool(tool), c.bar_ghost_size, false, icon, c.bar_zoom_glyph_size));
        }
        if fold.tools > 0 || fold.aircraft {
            right.push(self.ghost(Ctl::More, c.bar_ghost_size, false, Icon::More, c.bar_zoom_glyph_size));
        }
        if let Some(chip) = bar.aircraft.as_ref().filter(|_| !fold.aircraft) {
            let mut kids = vec![self.icon(Icon::Plane, c.bar_zoom_glyph_size, Ink::Quiet), self.fill_text(&chip.title, c.bar_chip_font, Ink::Text)];
            if let Some(dot) = chip.dot {
                kids.push(el(Style { size: sq(c.aircraft_status_dot_radius + c.aircraft_status_dot_radius, c.aircraft_status_dot_radius + c.aircraft_status_dot_radius), flex_shrink: 0.0, ..Default::default() }, Kind::Dot(dot), vec![]));
            }
            kids.push(self.chevron(false));
            let mut chip = self.chip(Ctl::Aircraft, kids);
            chip.style.flex_shrink = 0.0;
            right.push(chip);
        }
        match bar.page_actions {
            super::PageActions::None => {}
            super::PageActions::View { narrow } => {
                if narrow {
                    right.push(self.ghost(Ctl::AddWidget, c.bar_ghost_size, false, Icon::Plus, c.bar_zoom_glyph_size));
                }
                right.push(self.ghost(Ctl::Edit, c.bar_ghost_size, false, Icon::Edit, c.bar_zoom_glyph_size));
                right.push(self.ghost(Ctl::ExportPage, c.bar_ghost_size, false, Icon::Upload, c.bar_zoom_glyph_size));
            }
            super::PageActions::Arranging { .. } => {
                right.push(self.ghost(Ctl::AddWidget, c.bar_ghost_size, false, Icon::Plus, c.bar_zoom_glyph_size));
                right.push(self.ghost(Ctl::ResetLayout, c.bar_ghost_size, false, Icon::Undo, c.bar_zoom_glyph_size));
                right.push(el(
                    Style { size: tall(c.bar_chip_height), padding: pad(c.bar_chip_pad_left, c.bar_chip_pad_right, 0.0, 0.0), ..row(c.bar_chip_gap) },
                    Kind::Control(Ctl::Discard, Skin::plain(Hover::Fill, c.bar_chip_radius)),
                    vec![self.text(crate::arrange::DISCARD, c.bar_chip_font, Ink::Danger)],
                ));
                let done = el(
                    Style { size: tall(c.bar_chip_height), padding: pad(c.bar_chip_pad_left, c.bar_chip_pad_right, 0.0, 0.0), ..row(c.bar_chip_gap) },
                    Kind::Control(Ctl::Done, Skin::plain(Hover::Fill, c.bar_chip_radius)),
                    vec![self.icon(Icon::Check, c.bar_zoom_glyph_size, Ink::Tint), self.text(crate::arrange::DONE, c.bar_chip_font, Ink::Tint)],
                );
                let sep = el(Style { size: sq(self.hairline(), c.bar_sep_height), flex_shrink: 0.0, ..Default::default() }, Kind::Rule, vec![]);
                let menu = el(centred(c.bar_chip_height, c.bar_chip_height), Kind::Control(Ctl::DoneMenu, Skin::plain(Hover::Fill, c.bar_chip_radius)), vec![self.icon(Icon::ChevronDown, c.side_chev_size, Ink::Tint, )]);
                right.push(el(Style { size: tall(c.bar_chip_height), ..row(0.0) }, Kind::Split, vec![done, sep, menu]));
            }
        }
        if model.timeline.is_some() && !bar.page_actions.arranging() {
            let slider = el(
                Style { size: sq(c.bar_zoom_slider_width, c.bar_zoom_slider_height), margin: edge(c.bar_zoom_slider_margin, c.bar_zoom_slider_margin, 0.0, 0.0), flex_shrink: 0.0, ..Default::default() },
                Kind::Control(Ctl::Zoom, Skin::plain(Hover::None, 0.0)),
                vec![],
            );
            let label = el(Style { size: sq(c.bar_zoom_label_min_width.max(self.width("00 yr", c.side_pill_font)), self.line_height(c.side_pill_font)), flex_shrink: 0.0, ..Default::default() }, Kind::Slider, vec![]);
            right.push(el(
                row(c.bar_zoom_gap),
                Kind::Box,
                vec![self.ghost(Ctl::ZoomOut, c.bar_zoom_button_size, true, Icon::ZoomOut, c.bar_zoom_glyph_size), slider, self.ghost(Ctl::ZoomIn, c.bar_zoom_button_size, true, Icon::ZoomIn, c.bar_zoom_glyph_size), label],
            ));
        }
        if let Some(chip) = &bar.exporting {
            let mut chip = self.chip(Ctl::Exporting, vec![self.icon(Icon::Download, c.bar_zoom_glyph_size, Ink::Tint), self.fill_text(&chip.title, c.bar_chip_font, Ink::Text)]);
            chip.style.flex_shrink = 0.0;
            right.push(chip);
        }
        if let Some(worst) = bar.notices {
            right.push(self.inked_ghost(Ctl::Notices, c.bar_ghost_size, false, (Icon::Alert, Ink::Notice(worst)), c.bar_zoom_glyph_size));
        }
        let clear = c.caption_width * CAPTIONS as f32 - c.bar_pad_right;
        kids.push(el(Style { justify_content: JustifyContent::FLEX_END, padding: pad(0.0, clear.max(0.0), 0.0, 0.0), flex_grow: 1.0, flex_shrink: 1.0, flex_basis: length(0.0), ..row(c.bar_stub_gap) }, Kind::Region(Region::BarRight), right));
        let bar_row = el(Style { size: tall(c.bar_row_height), ..row(0.0) }, Kind::Region(Region::BarRow), kids);
        let mut column_kids = vec![bar_row];
        if model.timeline.is_some() {
            column_kids.push(el(Style { size: tall(c.line_height), margin: edge(0.0, 0.0, c.line_margin_top, 0.0), flex_shrink: 0.0, ..Default::default() }, Kind::Control(Ctl::Timeline, Skin::plain(Hover::None, 0.0)), vec![]));
        }
        let inner = el(Style { padding: pad(c.bar_pad_left, c.bar_pad_right, c.bar_pad_top, c.bar_pad_bottom), ..column(0.0) }, Kind::Region(Region::Bar), column_kids);
        let main = el(Style { flex_grow: 1.0, ..Default::default() }, Kind::Region(Region::Main), vec![]);
        zoned(el(Style { flex_grow: 1.0, flex_shrink: 1.0, flex_basis: length(0.0), min_size: Size { width: length(0.0), height: auto() }, ..column(0.0) }, Kind::Box, vec![inner, main]), Zone::Bar)
    }

    fn chip(&self, ctl: Ctl, kids: Vec<El>) -> El {
        let c = self.c;
        el(
            Style { size: tall(c.bar_chip_height), max_size: Size { width: length(c.bar_chip_max_width), height: auto() }, padding: pad(c.bar_chip_pad_left, c.bar_chip_pad_right, 0.0, 0.0), flex_shrink: 1.0, min_size: Size { width: length(c.bar_chip_height), height: auto() }, ..row(c.bar_chip_gap) },
            Kind::Control(ctl, Skin::glass(Face::Plain, Hover::Lift { raise: true, shadow: false }, c.bar_chip_radius)),
            kids,
        )
    }

    fn captions(&self, maximised: bool) -> El {
        let c = self.c;
        let button = |ctl: Ctl, icon: Icon, close: bool| el(centred(c.caption_width, c.caption_height), Kind::Control(ctl, Skin::plain(if close { Hover::Close } else { Hover::Fill }, 0.0)), vec![self.icon(icon, c.caption_glyph_size, Ink::Quiet)]);
        let restore = if maximised { Icon::WindowRestore } else { Icon::WindowMaximise };
        zoned(
            el(
                Style { position: Position::Absolute, inset: taffy::Rect { left: auto(), right: length(0.0), top: length(0.0), bottom: auto() }, ..row(0.0) },
                Kind::Box,
                vec![button(Ctl::Minimise, Icon::WindowMinimise, false), button(Ctl::Maximise, restore, false), button(Ctl::CloseWindow, Icon::Close, true)],
            ),
            Zone::Caption,
        )
    }

}

trait Grown {
    fn grown(self) -> Style;
}

impl Grown for Style {
    fn grown(self) -> Style {
        Style { flex_grow: 1.0, flex_shrink: 1.0, flex_basis: length(0.0), min_size: Size { width: length(0.0), height: auto() }, ..self }
    }
}

struct Flat {
    kind: Kind,
    zone: Zone,
    parent: Option<usize>,
    node: NodeId,
}

fn insert(tree: &mut TaffyTree<()>, e: El, zone: Zone, parent: Option<usize>, flat: &mut Vec<Flat>) -> Option<NodeId> {
    let zone = e.zone.unwrap_or(zone);
    let at = flat.len();
    let node = tree.new_leaf(e.style).ok()?;
    flat.push(Flat { kind: e.kind, zone, parent, node });
    let kids: Vec<NodeId> = e.children.into_iter().filter_map(|child| insert(tree, child, zone, Some(at), flat)).collect();
    tree.set_children(node, &kids).ok()?;
    Some(node)
}

fn place(mut e: El, origin: (f32, f32), size: (f32, f32), zone: Zone, clip: Option<Rect>, items: &mut Vec<Placed>) -> Vec<usize> {
    if e.style.size.width == Dimension::auto() && e.style.position != Position::Absolute {
        e.style.size.width = length(size.0);
    }
    let mut tree: TaffyTree<()> = TaffyTree::new();
    let mut flat = Vec::new();
    let Some(root) = insert(&mut tree, e, zone, None, &mut flat) else { return Vec::new() };
    if tree.compute_layout(root, Size { width: AvailableSpace::Definite(size.0), height: AvailableSpace::Definite(size.1) }).is_err() {
        return Vec::new();
    }
    let base = items.len();
    let mut placed = Vec::with_capacity(flat.len());
    for (at, f) in flat.iter().enumerate() {
        let Ok(l) = tree.layout(f.node) else { continue };
        let (ox, oy) = f.parent.map_or(origin, |p| (items[base + p].rect.x0, items[base + p].rect.y0));
        let rect = Rect::new(ox + l.location.x, oy + l.location.y, ox + l.location.x + l.size.width, oy + l.location.y + l.size.height);
        let owner = if matches!(f.kind, Kind::Control(..) | Kind::Hidden(_)) { Some(base + at) } else { f.parent.and_then(|p| items[base + p].owner) };
        items.push(Placed { kind: f.kind.clone(), rect, zone: f.zone, owner, parent: f.parent.map(|p| base + p), clip });
        placed.push(base + at);
    }
    placed
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fold {
    pub tools: usize,
    pub aircraft: bool,
}

fn shell(b: &Builder<'_>, model: &Model, size: (f32, f32), fold: Fold) -> (Vec<Placed>, (f32, f32)) {
    let mut root_kids = Vec::new();
    let mut contents = (0.0, 0.0);
    if let Some(side) = model.side.as_ref().filter(|side| !side.peeking) {
        let (el, pages, library) = b.sidebar(side, model.brand);
        contents = (pages, library);
        root_kids.push(el);
    }
    root_kids.push(b.bar(model, fold));
    root_kids.push(b.captions(model.maximised));
    let root = el(Style { display: Display::Flex, flex_direction: FlexDirection::Row, size: sq(size.0, size.1), ..Default::default() }, Kind::Box, root_kids);
    let mut items = Vec::new();
    place(root, (0.0, 0.0), size, Zone::Bar, None, &mut items);
    (items, contents)
}

fn content_width(items: &[Placed], group: usize) -> f32 {
    let kids: Vec<Rect> = items.iter().filter(|p| p.parent == Some(group)).map(|p| p.rect).collect();
    let (x0, x1) = kids.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, z), r| (a.min(r.x0), z.max(r.x1)));
    if kids.is_empty() { 0.0 } else { x1 - x0 }
}

fn deficit(items: &[Placed], c: &ChromeStyle) -> f32 {
    let (Some(row), Some(left), Some(right)) = (region(items, 0, Region::BarRow), region(items, 0, Region::BarLeft), region(items, 0, Region::BarRight)) else { return 0.0 };
    let joined = items.iter().find(|p| p.kind == Kind::Joined && p.parent == Some(row)).map_or(0.0, |p| p.rect.width() + c.bar_left_gap + c.bar_left_gap);
    let clear = c.caption_width * CAPTIONS as f32 - c.bar_pad_right;
    content_width(items, left) + joined + content_width(items, right) + clear.max(0.0) + c.bar_left_gap - items[row].rect.width()
}

pub fn lay_out(model: &Model, size: (f32, f32), tokens: &Tokens, c: &ChromeStyle, text: &dyn TextMeasure, scroll: &Scroll, analytics_rule: bool) -> Laid {
    if model.full_screen {
        let whole = Rect::new(0.0, 0.0, size.0, size.1);
        return Laid { size, bar: Rect::new(0.0, 0.0, size.0, 0.0), main: whole, ..Laid::default() };
    }
    let mut b = Builder { tokens, c, text, squeezed: false };
    let docked = model.side.as_ref().filter(|side| !side.peeking);
    let (mut items, mut contents) = shell(&b, model, size, Fold::default());
    if docked.is_some() && settings_below(&items, 0, size.1) {
        b.squeezed = true;
        (items, contents) = shell(&b, model, size, Fold::default());
    }
    let mut folded = Vec::new();
    let mut aircraft_folded = false;
    let list = model.bar.tools.as_ref().map(super::Tools::list).unwrap_or_default();
    if deficit(&items, c) >= 1.0 && (list.len() > 1 || model.bar.aircraft.is_some()) {
        let mut fold = Fold { tools: list.len().saturating_sub(1), aircraft: false };
        (items, contents) = shell(&b, model, size, fold);
        if deficit(&items, c) >= 1.0 && model.bar.aircraft.is_some() {
            fold.aircraft = true;
            (items, contents) = shell(&b, model, size, fold);
        }
        folded = list[list.len() - fold.tools..].to_vec();
        aircraft_folded = fold.aircraft;
    }
    let mut laid = Laid { size, folded, aircraft_folded, ..Laid::default() };
    let side_box = docked.and_then(|_| region(&items, 0, Region::Side));
    laid.side = side_box.map(|at| items[at].rect);
    laid.edge = laid.side.map(|side| Rect::new(side.x1 - b.hairline(), side.y0, side.x1, side.y1));
    laid.bar = region(&items, 0, Region::Bar).map_or_else(|| Rect::new(0.0, 0.0, size.0, 0.0), |at| items[at].rect);
    laid.main = region(&items, 0, Region::Main).map_or_else(|| Rect::new(laid.bar.x0, laid.bar.y1, size.0, size.1), |at| items[at].rect);
    laid.line = items.iter().find(|p| matches!(p.kind, Kind::Control(Ctl::Timeline, _))).map(|p| p.rect);
    if analytics_rule && laid.line.is_some() {
        let rule = Rect::new(laid.main.x0, laid.main.y0 - b.hairline(), laid.main.x1, laid.main.y0);
        laid.rule = Some(rule);
    }
    centre_joined(&mut items);
    if let (Some(side), Some(at)) = (docked, side_box) {
        lay_lists(&b, side, &mut items, at, contents, scroll, &mut laid);
    }
    if let Some(side) = model.side.as_ref().filter(|side| side.peeking) {
        let (start, room) = (items.len(), (side.width.min(size.0), size.1));
        let mut lists = place_side(&b, side, model.brand, room, &mut items);
        if !b.squeezed && settings_below(&items, start, size.1) {
            items.truncate(start);
            lists = place_side(&Builder { squeezed: true, ..b }, side, model.brand, room, &mut items);
        }
        laid.side = region(&items, start, Region::Side).map(|at| items[at].rect);
        laid.peeking = true;
        lay_lists(&b, side, &mut items, start, lists, scroll, &mut laid);
    }
    laid.items = items;
    laid
}

fn place_side(b: &Builder<'_>, side: &super::Side, brand: Option<scene_marks::ArtId>, room: (f32, f32), items: &mut Vec<Placed>) -> (f32, f32) {
    let (el, pages, library) = b.sidebar(side, brand);
    place(el, (0.0, 0.0), room, Zone::Side, None, items);
    (pages, library)
}

fn settings_below(items: &[Placed], from: usize, height: f32) -> bool {
    items[from..].iter().any(|p| matches!(p.kind, Kind::Control(Ctl::Settings, _)) && p.rect.y1.round() > height.round())
}

fn region(items: &[Placed], from: usize, region: Region) -> Option<usize> {
    items.iter().enumerate().skip(from).find(|(_, p)| p.kind == Kind::Region(region)).map(|(at, _)| at)
}

fn centre_joined(items: &mut [Placed]) {
    let Some(joined) = items.iter().position(|p| p.kind == Kind::Joined && p.zone == Zone::Bar) else { return };
    let Some(play) = items.iter().position(|p| matches!(p.kind, Kind::Control(Ctl::Play, _))) else { return };
    let Some(row_at) = items[joined].parent else { return };
    let row = items[row_at].rect;
    let (j, p) = (items[joined].rect, items[play].rect);
    let wanted = super::mid(row.x0, row.x1) - super::mid(p.x0, p.x1);
    let shown: Vec<Rect> = items.iter().enumerate().filter(|(at, q)| *at != joined && !matches!(q.kind, Kind::Box | Kind::Region(_)) && ancestor(items, *at, row_at)).map(|(_, q)| q.rect).collect();
    let left_end = shown.iter().filter(|r| r.x1 <= j.x0).map(|r| r.x1).fold(row.x0, f32::max);
    let right_start = shown.iter().filter(|r| r.x0 >= j.x1).map(|r| r.x0).fold(row.x1, f32::min);
    let least = left_end - j.x0;
    let off = wanted.clamp(least, (right_start - j.x1).max(least));
    for at in 0..items.len() {
        if at == joined || ancestor(items, at, joined) {
            items[at].rect = items[at].rect.translate(off, 0.0);
        }
    }
}

fn ancestor(items: &[Placed], at: usize, of: usize) -> bool {
    let mut up = items[at].parent;
    while let Some(k) = up {
        if k == of {
            return true;
        }
        up = items[k].parent;
    }
    false
}

fn lay_lists(b: &Builder<'_>, side: &super::Side, items: &mut Vec<Placed>, from: usize, contents: (f32, f32), scroll: &Scroll, laid: &mut Laid) {
    let c = b.c;
    if contents.0 > 0.0
        && let Some(region_at) = region(items, from, Region::Pages)
    {
        let region = items[region_at].rect;
        let max = (contents.0 - region.height()).max(0.0);
        let offset = scroll.pages.clamp(0.0, max);
        laid.pages = Some((region, contents.0));
        let step = c.nav_child_height + c.side_nav_gap;
        for (at, page) in side.pages.iter().enumerate() {
            let y = region.y0 + c.nav_children_pad_top + at as f32 * step - offset;
            if y + step < region.y0 || y > region.y1 {
                continue;
            }
            let count = page.count.to_string();
            let row = b.nav(Ctl::Page(at), page.icon, &page.label, page.current, true, vec![b.pill(&count)]);
            let x = region.x0 + c.nav_child_indent;
            place(row, (x, y), (region.x1 - x, c.nav_child_height), Zone::Side, Some(region), items);
        }
    }
    if contents.1 > 0.0
        && let Some(region_at) = region(items, from, Region::Library)
    {
        let region = items[region_at].rect;
        let max = (contents.1 - region.height()).max(0.0);
        let offset = scroll.library.clamp(0.0, max);
        laid.library = Some((region, contents.1));
        let step = c.lib_row_height + c.lib_list_gap;
        for (at, line) in side.library.iter().enumerate() {
            let y = region.y0 + at as f32 * step - offset;
            if y + step < region.y0 || y > region.y1 {
                continue;
            }
            place(b.library_line(at, line), (region.x0, y), (region.width(), c.lib_row_height), Zone::Side, Some(region), items);
        }
    }
}

pub fn rail(laid: &Laid, width: f32) -> Option<Rect> {
    laid.side.filter(|_| !laid.peeking).map(|side| Rect::new(side.x1 - width, side.y0, side.x1, side.y1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_state::app::Location;
    use crate::frame::{Bar, CampaignChip, LibLine, PageRow, Row, Side, Timeline, Transport, line};
    use scene_style::{FamilyStyles, Mode, Scale, Theme};

    struct Mono;

    impl TextMeasure for Mono {
        fn shape(&self, text: &str, style: &scene_style::TypeStyle, _: Option<f32>) -> scene_marks::ShapedText {
            scene_marks::ShapedText { glyphs: Vec::new(), width: text.chars().count() as f32 * style.size * 0.55, ascent: style.size * 0.8, descent: style.size * 0.2, truncated: false }
        }
    }

    fn row(at: usize, current: bool) -> LibLine {
        LibLine::Row(Box::new(Row {
            lead: Lead::Icon(Icon::File),
            title: format!("Campaign {at}"),
            spoken: format!("Show Campaign {at}"),
            hover: None,
            current,
            enter: Enter::Open(format!("c{at}.battleplan").into()),
            close: current.then(|| (app_state::session::Role(0), "Close".to_owned())),
            retry: None,
            edit: None,
            renaming: false,
        }))
    }

    fn model(location: Location, pages: usize, library: usize, peeking: bool) -> Model {
        Model {
            location,
            side: Some(Side {
                width: 268.0,
                peeking,
                campaign: Some(CampaignChip { title: "Germany 1936".into(), mods: Some("7 Mods".into()), flag: None }),
                map_current: location == Location::Map,
                analytics_open: true,
                pages: (0..pages).map(|at| PageRow { id: app_state::layout::PageId(format!("p{at}")), icon: Icon::Grid, label: format!("Page {at}"), count: at, current: at == 0 }).collect(),
                library: (0..library).map(|at| row(at, at == 0)).collect(),
                settings_current: false,
                update: false,
            }),
            bar: Bar {
                sidebar_shown: !peeking,
                breadcrumb: None,
                country: Some(crate::frame::CountryChip { title: "Germany".into(), note: None, flag: None, spoken: "Germany".into(), open: false }),
                transport: Some(Transport { playing: false, can_play: true, open: true, speed: "1 day/s".into(), speed_open: false }),
                history: None,
                page_actions: if location == Location::Analytics { crate::frame::PageActions::View { narrow: false } } else { crate::frame::PageActions::None },
                aircraft: None,
                exporting: None,
                notices: None,
                map_loading: None,
                tools: (location == Location::Map).then(|| crate::frame::Tools { restart: false, popout: Some(false), full_screen: true, camera: Some((0, true)), overlays: false, export: true, muted: Some(false) }),
            },
            timeline: Some(Timeline { extent: line::Extent { first: 0.0, last: 10_000.0 }, position: 500.0, gaps: Vec::new(), marks: Vec::new(), enabled: true, playing: false, key: 1 }),
            maximised: false,
            full_screen: false,
            brand: None,
        }
    }

    fn laid(model: &Model, size: (f32, f32), scroll: &Scroll) -> Laid {
        let scale = Scale::new(1.0).expect("a unit scale");
        let tokens = Tokens::resolve(Theme::built_in(Mode::Light), scale);
        let styles = FamilyStyles::at(scale);
        lay_out(model, size, &tokens, &styles.chrome, &Mono, scroll, true)
    }

    #[test]
    fn the_shell_splits_into_sidebar_bar_and_a_main_view_below_the_timeline_with_a_rule() {
        let m = model(Location::Analytics, 7, 4, false);
        let l = laid(&m, (1600.0, 1000.0), &Scroll::default());
        let side = l.side.expect("a docked sidebar");
        assert_eq!((side.x0, side.width()), (0.0, 268.0));
        assert_eq!(l.bar.x0, side.x1, "the bar starts where the sidebar ends");
        let line = l.line.expect("a timeline");
        assert!(line.y0 > l.rect_of(Ctl::Play).expect("play").y1, "the timeline is under the top bar row");
        assert!((l.main.y0 - line.y1).abs() < 20.0 && l.main.y0 >= line.y1, "the main view starts below the timeline: {:?} {line:?}", l.main);
        assert_eq!(l.rule.map(|rule| rule.y1), Some(l.main.y0));
        let edge = l.edge.expect("a docked sidebar has an edge");
        assert_eq!((edge.x1, edge.y0, edge.y1), (l.main.x0, side.y0, side.y1), "the sidebar's edge runs its full height and ends where the main view starts");
        let campaign_rule = l.items.iter().find(|p| p.kind == Kind::Rule && p.zone == Zone::Side).expect("the rule under the campaign");
        assert_eq!((campaign_rule.rect.y1, campaign_rule.rect.x1), (l.main.y0, edge.x0), "the rule under the campaign continues the bar's rule up to the sidebar's edge");
        let close = l.rect_of(Ctl::CloseWindow).expect("window controls");
        assert_eq!(close.x1, 1600.0);
        let zoom_in = l.rect_of(Ctl::ZoomIn).expect("zoom");
        assert!(zoom_in.x1 < l.rect_of(Ctl::Minimise).expect("minimise").x0, "zoom clears the window controls");
        let play = l.rect_of(Ctl::Play).expect("play");
        let mid = (l.bar.x0 + l.bar.x1) * 0.5;
        assert!((play.centre().x - mid).abs() < 2.0, "play sits in the middle of the bar: {} vs {mid}", play.centre().x);
    }

    #[test]
    fn every_control_is_hit_at_its_centre_and_rounded_corners_miss() {
        let m = model(Location::Analytics, 7, 4, false);
        let l = laid(&m, (1600.0, 1000.0), &Scroll::default());
        for (_, ctl, _, rect, clip) in l.controls() {
            let shown = clip.map_or(rect, |clip| intersect(rect, clip));
            if shown.width() < 1.0 || shown.height() < 1.0 {
                continue;
            }
            let at = shown.centre();
            let hit = l.hit(at.x, at.y);
            assert!(hit == Some(ctl) || matches!((ctl, hit), (Ctl::Line(_) | Ctl::Search | Ctl::Campaign | Ctl::Analytics, Some(_))), "{ctl:?} at its centre hit {hit:?}");
        }
        let play = l.rect_of(Ctl::Play).expect("play");
        assert_ne!(l.hit(play.x0 + 0.5, play.y0 + 0.5), Some(Ctl::Play), "the round play button misses at its box corner");
        for id in ["cyanotype", "situation-room"] {
            let theme = scene_style::BuiltInTheme::find(id).expect("a square-cornered built-in theme");
            let styled = Theme::overridden(theme.half(Mode::Light).inputs, &theme.overrides(Mode::Light)).expect("the theme clears the gate").with_appearance(&scene_style::Appearance::of(&theme.style, scene_style::ChartMotion::Smooth));
            let tokens = Tokens::resolve(&styled, Scale::new(1.0).expect("a unit scale"));
            let square = lay_out(&m, (1600.0, 1000.0), &tokens, &tokens.styles().chrome, &Mono, &Scroll::default(), true);
            let play = square.rect_of(Ctl::Play).expect("play");
            let corner = tokens.radius.get(RadiusRole::Round);
            assert_eq!(square.hit(play.x0 + corner, play.y0 + corner), Some(Ctl::Play), "under {id} the play button takes the theme's round radius, so it is hit near its box corner");
        }
    }

    #[test]
    fn long_lists_scroll_inside_their_regions_and_never_overlap_the_settings_row() {
        let m = model(Location::Analytics, 40, 200, false);
        let l = laid(&m, (1400.0, 800.0), &Scroll::default());
        let (pages, content) = l.pages.expect("a pages region");
        assert!(pages.height() < content, "forty pages overflow their region");
        let settings = l.rect_of(Ctl::Settings).expect("settings");
        let (library, _) = l.library.expect("a library region");
        assert!(library.y1 <= settings.y0 + 0.5, "the library stops above Settings: {library:?} {settings:?}");
        assert!(settings.y1 <= 800.0);
        let first = l.rect_of(Ctl::Line(0)).expect("the first library row");
        let scrolled = laid(&m, (1400.0, 800.0), &Scroll { pages: 0.0, library: 1e9 });
        assert!(scrolled.rect_of(Ctl::Line(0)).is_none_or(|rect| rect.height() < 1.0), "scrolled to the end, the first row is clipped away");
        assert!(scrolled.rect_of(Ctl::Line(199)).is_some_and(|rect| rect.y1 <= library.y1 + 0.5 && rect.height() > 1.0), "and the last row is shown");
        assert!(first.y0 >= library.y0 - 0.5);
        let short = laid(&m, (640.0, 400.0), &Scroll::default());
        let settings = short.rect_of(Ctl::Settings).expect("settings");
        assert!(settings.y1 <= 400.0, "a window too short for the lists' kept rows still shows Settings: {settings:?}");
        let (library, _) = short.library.expect("a library region");
        assert!(library.y1 <= settings.y0 + 0.5, "and the library still stops above it: {library:?} {settings:?}");
    }

    #[test]
    fn many_pages_scroll_in_their_own_region_above_a_short_library_and_settings() {
        let m = model(Location::Analytics, 40, 3, false);
        let l = laid(&m, (1600.0, 1000.0), &Scroll::default());
        let (pages, content) = l.pages.expect("a pages region");
        assert!(pages.height() < content, "forty pages scroll inside their region");
        let (library, _) = l.library.expect("a library region");
        let search = l.rect_of(Ctl::Search).expect("the library search");
        assert!(pages.y1 <= search.y0 - 0.5, "the page list stops above the Library: {pages:?} {search:?}");
        let settings = l.rect_of(Ctl::Settings).expect("settings");
        for at in 0..3 {
            let line = l.rect_of(Ctl::Line(at)).expect("every library line is shown");
            assert!(line.y0 >= library.y0 - 0.5 && line.y1 <= library.y1 + 0.5 && line.y1 <= settings.y0 + 0.5, "library line {at} sits in its region above Settings: {line:?} {library:?} {settings:?}");
        }
    }

    #[test]
    fn a_narrow_window_keeps_the_bar_inside_the_window_and_a_hidden_sidebar_gives_the_bar_the_width() {
        let m = model(Location::Analytics, 3, 3, false);
        let l = laid(&m, (900.0, 700.0), &Scroll::default());
        for (_, ctl, _, rect, _) in l.controls() {
            assert!(rect.x0 >= -0.5 && rect.x1 <= 900.5, "{ctl:?} at {rect:?} leaves a 900 pt window");
        }
        let mut hidden = model(Location::Map, 3, 3, false);
        hidden.side = None;
        let l = laid(&hidden, (900.0, 700.0), &Scroll::default());
        assert_eq!(l.bar.x0, 0.0);
        assert!(l.side.is_none());
        assert_eq!(l.main.x0, 0.0);
    }

    #[test]
    fn map_tools_sit_in_the_bar_before_zoom_and_fold_into_more_only_when_the_bar_runs_out_of_room() {
        let m = model(Location::Map, 3, 3, false);
        let all = m.bar.tools.as_ref().expect("map tools").list();
        assert_eq!(all, [Tool::Settings, Tool::PopOut, Tool::FullScreen, Tool::Camera(0), Tool::Camera(1), Tool::Camera(2), Tool::Overlays, Tool::Export, Tool::Mute], "Map Settings, Pop Out Map, Full Screen, then the camera, then Export Map and Mute");
        let wide = laid(&m, (2400.0, 900.0), &Scroll::default());
        assert!(wide.folded.is_empty() && wide.find(Ctl::More).is_none(), "a wide bar shows every tool");
        let rects: Vec<Rect> = all.iter().map(|tool| wide.rect_of(Ctl::Tool(*tool)).expect("each tool is in the bar")).collect();
        assert!(rects.windows(2).all(|pair| pair[0].x1 <= pair[1].x0), "tools run left to right in their order");
        let zoom = wide.rect_of(Ctl::ZoomOut).expect("zoom");
        assert!(rects.iter().all(|rect| rect.x1 <= zoom.x0 && rect.y1 <= wide.line.expect("timeline").y0), "every tool sits in the bar row before zoom, never on the map");
        assert!(rects.iter().all(|rect| rect.y0 < wide.main.y0), "nothing rests on the map");
        let rules = wide.items.iter().filter(|p| p.kind == Kind::Rule && p.zone == Zone::Bar && p.rect.x0 >= rects[0].x0 && p.rect.x1 <= rects[rects.len() - 1].x1).count();
        assert_eq!(rules, 2, "a rule sets the camera apart from the window tools and from export and mute");
        let narrow = laid(&m, (800.0, 700.0), &Scroll::default());
        assert!(!narrow.folded.is_empty(), "a narrow bar folds tools into More");
        let more = narrow.rect_of(Ctl::More).expect("a More button");
        let speed = narrow.rect_of(Ctl::Speed).expect("speed");
        assert!(speed.x1 <= more.x0 && speed.x1 <= narrow.rect_of(Ctl::Tool(all[0])).map_or(f32::INFINITY, |rect| rect.x0), "the tools left in the bar never slide under play and speed");
        for tool in &narrow.folded {
            assert!(narrow.find(Ctl::Tool(*tool)).is_none(), "{tool:?} lives in More, not the bar");
        }
        assert_eq!(narrow.folded.as_slice(), &all[1..], "at 800 px only Map Settings stays; every other tool folds into More Map Tools");
        assert!(narrow.find(Ctl::Tool(Tool::Settings)).is_some());
    }

    #[test]
    fn the_aircraft_chip_sits_with_the_map_tools_before_zoom_and_folds_into_more_after_them() {
        let mut m = model(Location::Map, 3, 3, false);
        m.bar.aircraft = Some(crate::frame::AircraftChip { title: "Free Camera".into(), spoken: "Aircraft: none, free camera".into(), tip: String::new(), open: false, dot: None });
        let all = m.bar.tools.as_ref().expect("map tools").list();
        let wide = laid(&m, (2400.0, 900.0), &Scroll::default());
        let chip = wide.rect_of(Ctl::Aircraft).expect("the chip is in the bar");
        let last = wide.rect_of(Ctl::Tool(all[all.len() - 1])).expect("the last tool");
        assert!(last.x1 <= chip.x0 && chip.x1 <= wide.rect_of(Ctl::ZoomOut).expect("zoom").x0, "the chip follows the map tools and comes before zoom: {last:?} {chip:?}");
        let speed = wide.rect_of(Ctl::Speed).expect("speed");
        let first = wide.rect_of(Ctl::Tool(all[0])).expect("the first tool");
        assert!(first.x0 > speed.x1 && first.x0 < chip.x0, "nothing but the map tools' own edge comes after play and speed");
        for width in (700..=2400).rev().step_by(25) {
            let l = laid(&m, (width as f32, 900.0), &Scroll::default());
            assert_eq!(l.aircraft_folded, l.find(Ctl::Aircraft).is_none(), "{width}: the chip is either in the bar or in More");
            assert!(!l.aircraft_folded || l.folded == all[1..], "{width}: the chip folds only once every tool but Map Settings has");
            if let (Some(chip), Some(speed)) = (l.rect_of(Ctl::Aircraft), l.rect_of(Ctl::Speed)) {
                assert!(chip.x0 >= speed.x1, "{width}: the chip never slides under play and speed");
            }
        }
        let narrow = laid(&m, (760.0, 900.0), &Scroll::default());
        assert!(narrow.aircraft_folded && narrow.find(Ctl::More).is_some(), "out of room, the chip lives in More");
    }

    #[test]
    fn a_loading_map_shows_its_chip_leading_the_map_tools_and_nothing_sits_over_the_map() {
        let mut m = model(Location::Map, 3, 3, false);
        assert_eq!(laid(&m, (1600.0, 900.0), &Scroll::default()).rect_of(Ctl::MapLoading), None, "a drawn map shows no chip");
        assert!(laid(&m, (1600.0, 900.0), &Scroll::default()).items.iter().all(|p| !matches!(&p.kind, Kind::Text { text, .. } if text == crate::map::LOADING_MAP)), "and no bare label");
        for width in [2400.0, 1600.0, 1100.0, 800.0] {
            m.bar.map_loading = None;
            let still = laid(&m, (width, 900.0), &Scroll::default()).rect_of(Ctl::Play).expect("play");
            m.bar.map_loading = Some("Rivers, Trees".into());
            let l = laid(&m, (width, 900.0), &Scroll::default());
            let speed = l.rect_of(Ctl::Speed).expect("speed");
            if width >= 2400.0 {
                assert_eq!(l.rect_of(Ctl::Play).expect("play"), still, "{width}: with room, play and speed never move when the chip comes and goes");
            }
            let chip = l.rect_of(Ctl::MapLoading).expect("the chip is in the bar");
            assert!(chip.x0 >= speed.x1, "{width}: the chip never slides under play and speed");
            assert!(chip.y1 <= l.main.y0, "{width}: the chip sits in the bar, above the map");
            let first = l.rect_of(Ctl::Tool(Tool::Settings)).expect("Map Settings");
            assert!(chip.x1 <= first.x0, "{width}: the chip leads the map tools");
            assert!(l.items.iter().any(|p| p.kind == Kind::Spinner && p.rect.x0 >= chip.x0 && p.rect.x1 <= chip.x1), "{width}: a turning arc leads the chip");
        }
    }

    #[test]
    fn an_export_running_behind_shows_its_chip_in_the_right_group_away_from_play() {
        let mut m = model(Location::Analytics, 3, 3, false);
        m.bar.exporting = Some(crate::frame::ExportChip { title: "Exporting 23%".into(), spoken: "Exporting 23%".into() });
        let l = laid(&m, (1600.0, 900.0), &Scroll::default());
        let chip = l.rect_of(Ctl::Exporting).expect("the chip is in the bar");
        let speed = l.rect_of(Ctl::Speed).expect("speed");
        let export = l.rect_of(Ctl::ExportPage).expect("export");
        assert!(chip.x0 > speed.x1 && chip.x0 >= export.x1, "the chip sits at the right end of the bar, never beside play: {chip:?} {speed:?}");
    }

    #[test]
    fn editing_shows_add_reset_discard_and_done_with_its_menu_and_hides_edit_export_and_zoom() {
        let mut m = model(Location::Analytics, 3, 3, false);
        m.bar.page_actions = crate::frame::PageActions::Arranging { reset: false };
        let l = laid(&m, (1600.0, 900.0), &Scroll::default());
        let order: Vec<Rect> = [Ctl::AddWidget, Ctl::ResetLayout, Ctl::Discard, Ctl::Done, Ctl::DoneMenu].iter().map(|ctl| l.rect_of(*ctl).unwrap_or_else(|| panic!("{ctl:?} is shown while editing"))).collect();
        assert!(order.windows(2).all(|pair| pair[0].x1 <= pair[1].x0 + 0.5), "add, reset, discard, done and its menu run left to right");
        for gone in [Ctl::Edit, Ctl::ExportPage, Ctl::ZoomIn, Ctl::ZoomOut, Ctl::Zoom] {
            assert!(l.find(gone).is_none(), "{gone:?} gives way while editing");
        }
        let centre = l.rect_of(Ctl::DoneMenu).expect("menu").centre();
        assert_eq!(l.hit(centre.x, centre.y), Some(Ctl::DoneMenu), "the menu half of Done is its own target");
    }

    #[test]
    fn a_narrow_page_offers_add_widget_beside_an_edit_held_back_by_name() {
        let mut m = model(Location::Analytics, 3, 3, false);
        m.bar.page_actions = crate::frame::PageActions::View { narrow: true };
        let l = laid(&m, (680.0, 760.0), &Scroll::default());
        let (add, edit) = (l.rect_of(Ctl::AddWidget).expect("Add Widget is offered on a stacked page"), l.rect_of(Ctl::Edit).expect("Edit stays in place"));
        assert!(add.x1 <= edit.x0 + 0.5, "add comes before edit");
        assert_eq!(m.bar.page_actions.held_back(Ctl::Edit), Some(app_state::layout::WIDEN_TO_EDIT), "and edit says why it can't be used");
        assert_eq!(m.bar.page_actions.held_back(Ctl::AddWidget), None);
        let wide = crate::frame::PageActions::View { narrow: false };
        m.bar.page_actions = wide;
        assert!(laid(&m, (1600.0, 900.0), &Scroll::default()).find(Ctl::AddWidget).is_none() && wide.held_back(Ctl::Edit).is_none(), "a wide page edits as before");
    }
}

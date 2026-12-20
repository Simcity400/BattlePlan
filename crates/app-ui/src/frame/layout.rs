use scene_marks::{Rect, TextMeasure};
use scene_style::{ChromeStyle, RadiusRole, StrokeRole, Tokens, TypeRole};
use taffy::prelude::*;
use widget_core::art::Art;
use widget_core::icons::Icon;

use super::{Ctl, Enter, Float, Lead, LibLine, Model, Scroll, Tool};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hover {
    None,
    Glow,
    Fill,
    Close,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Skin {
    pub button: Option<scene_controls::Kind>,
    pub hover: Hover,
    pub press: bool,
    pub radius: f32,
    pub tint: bool,
    pub step: Option<Icon>,
}

impl Skin {
    const fn plain(hover: Hover, radius: f32) -> Skin {
        Skin { button: None, hover, press: false, radius, tint: false, step: None }
    }

    const fn button(kind: scene_controls::Kind, radius: f32) -> Skin {
        Skin { button: Some(kind), press: true, ..Skin::plain(Hover::None, radius) }
    }

    const fn tinted(radius: f32) -> Skin {
        Skin { tint: true, ..Skin::plain(Hover::None, radius) }
    }

    const fn step(icon: Icon, radius: f32) -> Skin {
        Skin { step: Some(icon), press: true, ..Skin::plain(Hover::Fill, radius) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ink {
    Text,
    Quiet,
    Faint,
    Tint,
    Accent,
    Danger,
    Notice(crate::components::Severity),
    Own(scene_marks::Color),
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
    PageName(usize),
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
    Note,
    Actions,
    Line,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Box,
    Region(Region),
    Text { text: String, role: TypeRole, ink: Ink },
    Icon { icon: Icon, ink: Ink, turn: bool },
    Art { art: Art },
    Brand(Option<scene_marks::ArtId>),
    Rule,
    Control(Ctl, Skin),
    Joined,
    Split,
    Dot(super::Dot),
    Ring(f32),
    Upgrade(Option<f32>),
    Step(u8),
    Slot(Slot),
    Hidden(Ctl),
    Span,
    Rail { scroll: f32, extent: f32 },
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
    pub pages: Option<(Rect, f32)>,
    pub pages_clip: Option<(Rect, Rect, f32)>,
    pub library: Option<(Rect, f32)>,
    pub loading_upgrade: bool,
    pub tint: Option<(Rect, Rect)>,
    pub scrim: Option<(Rect, f32)>,
    pub folded: Vec<Tool>,
    pub aircraft_folded: bool,
    pub peeking: bool,
    pub leaving: Vec<Placed>,
    pub outgoing: bool,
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

    pub fn floating(&self) -> bool {
        self.peeking || self.scrim.is_some()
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
        let size = scene_controls::chip::shell(self.c).chevron;
        el(Style { size: sq(size, size), flex_shrink: 0.0, ..Default::default() }, Kind::Icon { icon: Icon::ChevronDown, ink: Ink::Faint, turn }, vec![])
    }

    fn step(&self, ctl: Ctl, icon: Icon) -> El {
        let size = chrome_controls::metrics::zoom(self.c).hit;
        el(centred(size, size), Kind::Control(ctl, Skin::step(icon, self.round(size))), vec![])
    }

    fn tally(&self, count: &str, ink: Ink) -> El {
        let mut tally = self.text(count, self.c.side_tally_font, ink);
        tally.style.margin = push_right();
        tally
    }

    fn tally_beside(mut tally: El) -> El {
        tally.style.margin = taffy::Rect::zero();
        tally
    }

    fn flag(&self, art: &Art, (w, h): (f32, f32)) -> El {
        el(Style { size: sq(w, h), flex_shrink: 0.0, ..Default::default() }, Kind::Art { art: art.clone() }, vec![])
    }

    fn ghost(&self, ctl: Ctl, size: f32, round: bool, icon: Icon, glyph: f32) -> El {
        self.inked_ghost(ctl, size, round, (icon, Ink::Quiet), glyph)
    }

    fn action(&self, ctl: Ctl, icon: Icon, word: Option<&str>) -> El {
        let c = self.c;
        match word {
            Some(word) => el(
                Style { size: tall(c.bar_ghost_size), padding: pad(c.bar_chip_pad_left, c.bar_chip_pad_right, 0.0, 0.0), flex_shrink: 0.0, ..row(c.bar_chip_gap) },
                Kind::Control(ctl, Skin::plain(Hover::Fill, c.bar_ghost_radius)),
                vec![self.icon(icon, c.bar_icon_size, Ink::Quiet), self.text(word, c.bar_chip_font, Ink::Quiet)],
            ),
            None => self.ghost(ctl, c.bar_ghost_size, false, icon, c.bar_icon_size),
        }
    }

    fn inked_ghost(&self, ctl: Ctl, size: f32, round: bool, (icon, ink): (Icon, Ink), glyph: f32) -> El {
        let skin = Skin::plain(Hover::Fill, if round { self.round(size) } else { self.c.bar_ghost_radius });
        el(centred(size, size), Kind::Control(ctl, skin), vec![self.icon(icon, glyph, ink)])
    }

    fn wrap(&self, text: &str, role: TypeRole, room: f32, most: usize) -> Vec<String> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let mut lines = Vec::new();
        let mut at = 0;
        while at < words.len() {
            if lines.len() + 1 >= most.max(1) {
                lines.push(words[at..].join(" "));
                break;
            }
            let mut line = words[at].to_owned();
            at += 1;
            while at < words.len() && self.width(&format!("{line} {}", words[at]), role) <= room {
                line.push(' ');
                line.push_str(words[at]);
                at += 1;
            }
            lines.push(line);
        }
        if lines.is_empty() {
            lines.push(String::new());
        }
        lines
    }

    fn nav(&self, ctl: Ctl, icon: &crate::icon_style::Drawn, label: &str, (current, child, tinted): (bool, bool, bool), extra: Vec<El>) -> El {
        let c = self.c;
        let (height, glyph, role) = match (child, current) {
            (true, true) => (c.nav_child_height, c.nav_child_icon_size, c.nav_child_current_font),
            (true, false) => (c.nav_child_height, c.nav_child_icon_size, c.nav_child_font),
            (false, true) => (c.nav_parent_height, c.nav_parent_icon_size, c.nav_parent_current_font),
            (false, false) => (c.nav_parent_height, c.nav_parent_icon_size, c.nav_parent_font),
        };
        let lead = match icon {
            crate::icon_style::Drawn::Glyph(icon, own) => self.icon(*icon, glyph, own.map_or(if current { Ink::Accent } else { Ink::Quiet }, Ink::Own)),
            crate::icon_style::Drawn::Image(art) => el(Style { size: sq(glyph, glyph), flex_shrink: 0.0, ..Default::default() }, Kind::Art { art: art.clone() }, vec![]),
        };
        let ink = match (current, child) {
            (true, _) => Ink::Accent,
            (false, true) => Ink::Quiet,
            (false, false) => Ink::Text,
        };
        let mut kids = vec![lead, self.fill_text(label, role, ink)];
        kids.extend(extra);
        let skin = match (current, tinted) {
            (true, true) => Skin::tinted(c.nav_item_radius),
            (true, false) => Skin::plain(Hover::None, c.nav_item_radius),
            (false, _) => Skin::plain(Hover::Glow, c.nav_item_radius),
        };
        el(Style { size: tall(height), padding: pad(c.nav_item_pad_left, c.nav_item_pad_right, 0.0, 0.0), ..row(c.nav_item_gap) }, Kind::Control(ctl, skin), kids)
    }

    fn library_row(&self, at: usize, entry: &super::Row) -> El {
        let c = self.c;
        let lead = match &entry.lead {
            Lead::Flag(art) => self.flag(art, (self.c.side_flag_width, self.c.side_flag_height)),
            Lead::Icon(icon) => el(centred(c.side_flag_width, c.side_flag_height), Kind::Box, vec![self.icon(*icon, c.nav_child_icon_size, Ink::Quiet)]),
        };
        let role = if entry.current { c.nav_child_current_font } else { c.nav_child_font };
        let mut kids = vec![lead];
        if entry.renaming {
            kids.push(el(Style { size: tall(c.lib_row_height), ..grow() }, Kind::Slot(Slot::Rename(at)), vec![]));
        } else {
            kids.push(self.fill_text(&entry.title, role, Ink::Text));
        }
        let action = |ctl: Ctl, icon: Icon| {
            let mut ghost = self.ghost(ctl, c.lib_add_size, true, icon, c.lib_add_glyph_size);
            ghost.kind = Kind::Hidden(ctl);
            ghost
        };
        let mut trailing = Vec::new();
        if let Some(pinned) = entry.edit.as_ref().and_then(|edit| edit.pinned) {
            let pin = Ctl::Pin(at);
            trailing.push(if pinned {
                self.inked_ghost(pin, c.lib_add_size, true, (Icon::Pin, Ink::Accent), c.lib_add_glyph_size)
            } else {
                action(pin, Icon::Pin)
            });
        }
        if entry.close.is_some() {
            trailing.push(action(Ctl::Close(at), Icon::Close));
        }
        let actions_width = trailing.len() as f32 * c.lib_add_size;
        if !trailing.is_empty() {
            kids.push(el(Style { margin: push_right(), ..row(0.0) }, Kind::Box, trailing));
        }
        if let Some(upgrade) = entry.upgrade {
            let style = Style {
                position: Position::Absolute,
                inset: taffy::Rect { left: length(c.lib_row_pad_left), right: length(c.lib_row_pad_right + actions_width + c.lib_row_gap), top: auto(), bottom: length(self.hairline()) },
                ..column(0.0)
            };
            let bar = el(Style { size: tall(c.slider_track_height), ..Default::default() }, Kind::Upgrade(upgrade.progress), vec![]);
            kids.push(el(style, Kind::Control(Ctl::Upgrade(at), Skin::plain(Hover::None, 0.0)), vec![bar]));
        }
        let skin = if entry.current { Skin::tinted(c.lib_row_radius) } else { Skin::plain(Hover::Glow, c.lib_row_radius) };
        el(Style { size: tall(c.lib_row_height), padding: pad(c.lib_row_pad_left, c.lib_row_pad_right, 0.0, 0.0), ..row(c.lib_row_gap) }, Kind::Control(Ctl::Line(at), skin), kids)
    }

    fn library_line(&self, at: usize, line: &LibLine) -> El {
        let c = self.c;
        match line {
            LibLine::Row(row) => self.library_row(at, row),
            LibLine::Note(text, _) => el(
                Style { size: tall(c.lib_row_height), padding: pad(c.lib_row_pad_left, c.lib_row_pad_right, 0.0, 0.0), ..row(0.0) },
                Kind::Control(Ctl::Line(at), Skin::plain(Hover::None, c.lib_row_radius)),
                vec![self.fill_text(text, c.side_caption_font, Ink::Faint)],
            ),
            LibLine::Action(label, enter) => {
                let icon = match enter {
                    Enter::PickFolder | Enter::Setup => Icon::Folder,
                    Enter::Retry | Enter::Refresh | Enter::EditsRetry => Icon::Refresh,
                    Enter::Recover(_, failure) => failure.icon(),
                    Enter::EditsDismiss => Icon::Close,
                    Enter::Show(_) | Enter::Open(_) => Icon::File,
                    Enter::Detail(_) => Icon::Info,
                };
                let kids = vec![el(centred(c.side_flag_width, c.side_flag_height), Kind::Box, vec![self.icon(icon, c.nav_child_icon_size, Ink::Quiet)]), self.fill_text(label, c.nav_child_font, Ink::Quiet)];
                el(Style { size: tall(c.lib_row_height), padding: pad(c.lib_row_pad_left, c.lib_row_pad_right, 0.0, 0.0), ..row(c.lib_row_gap) }, Kind::Control(Ctl::Line(at), Skin::plain(Hover::Glow, c.lib_row_radius)), kids)
            }
        }
    }

    fn campaign_head(&self, chip: &super::CampaignChip, width: f32) -> El {
        let c = self.c;
        let inset = c.side_brand_pad_left;
        let room = (width - c.side_pad_left - c.side_pad_right - inset - inset - c.side_campaign_flag_width - c.side_campaign_gap - c.side_title_gap - c.side_chev_size).max(0.0);
        let lines = self.wrap(&chip.title, c.side_campaign_font, room, c.side_campaign_title_lines_count as usize);
        let mut words: Vec<El> = lines
            .iter()
            .map(|line| el(Style { size: sq(self.width(line, c.side_campaign_font).min(room), self.line_height(c.side_campaign_font)), flex_shrink: 0.0, ..Default::default() }, Kind::Text { text: line.clone(), role: c.side_campaign_font, ink: Ink::Text }, vec![]))
            .collect();
        if let Some(mods) = &chip.mods {
            words.push(self.text(mods, c.side_caption_font, Ink::Faint));
        }
        let (w, h) = (c.side_campaign_flag_width, c.side_campaign_flag_height);
        let flag = match &chip.flag {
            Some(art) => el(Style { size: sq(w, h), flex_shrink: 0.0, ..Default::default() }, Kind::Art { art: art.clone() }, vec![]),
            None => el(centred(w, h), Kind::Box, vec![self.icon(Icon::Flag, c.nav_parent_icon_size, Ink::Quiet)]),
        };
        let mut chevron = self.chevron(false);
        chevron.style.margin = edge(c.side_title_gap, 0.0, 0.0, 0.0);
        el(
            Style { padding: pad(inset, inset, inset, inset), ..row(c.side_campaign_gap) },
            Kind::Control(Ctl::Campaign, Skin::plain(Hover::Glow, c.nav_item_radius)),
            vec![flag, el(Style { ..column(0.0) }.grown(), Kind::Box, words), chevron],
        )
    }

    fn sidebar(&self, side: &super::Side, brand: Option<scene_marks::ArtId>) -> (El, f32, f32) {
        let c = self.c;
        let brand = el(
            Style { size: tall(c.bar_row_height), padding: pad(c.side_brand_pad_left, 0.0, 0.0, 0.0), ..row(c.side_brand_gap) },
            Kind::Box,
            vec![el(centred(c.side_brand_tile_size, c.side_brand_tile_size), Kind::Brand(brand), vec![]), self.text(crate::chrome::app_name(), c.side_brand_font, Ink::Text)],
        );
        let mut top = vec![brand];
        let campaign = side.campaign.as_ref().filter(|_| !side.archive);
        if let Some(chip) = campaign {
            top.push(el(Style { flex_grow: 1.0, justify_content: JustifyContent::CENTER, ..column(0.0) }, Kind::Box, vec![self.campaign_head(chip, side.width)]));
        }
        let head = c.bar_row_height + if campaign.is_some() { c.line_height } else { 0.0 };
        let mut kids = vec![el(Style { size: tall(head), ..column(0.0) }, Kind::Box, top)];
        kids.push(el(Style { size: tall(self.hairline() + c.side_head_gap), flex_shrink: 0.0, ..Default::default() }, Kind::Box, vec![]));
        let mut pages_content = 0.0;
        if campaign.is_some() {
            let mut nav = vec![self.nav(Ctl::Map, &side.icons.map, crate::chrome::CAMPAIGN_MAP, (side.map_current, false, true), vec![])];
            nav.push(el(
                Style { size: tall(self.hairline()), margin: edge(c.side_sep_margin_x, c.side_sep_margin_x, c.side_sep_margin_y, c.side_sep_margin_y), flex_shrink: 0.0, ..Default::default() },
                Kind::Rule,
                vec![],
            ));
            let add = el(centred(c.lib_add_size, c.lib_add_size), Kind::Control(Ctl::AddPage, Skin::plain(Hover::Fill, c.lib_add_radius)), vec![self.icon(Icon::Plus, c.lib_add_glyph_size, Ink::Faint)]);
            let trailing = el(Style { margin: push_right(), ..row(0.0) }, Kind::Box, vec![add, self.chevron(!side.analytics_open)]);
            nav.push(self.nav(Ctl::Analytics, &side.icons.analytics, crate::chrome::ANALYTICS, (false, false, false), vec![trailing]));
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
        }
        let add = self.ghost(Ctl::AddRecording, c.lib_add_size, true, Icon::Plus, c.lib_add_glyph_size);
        let trailing = el(Style { margin: push_right(), ..row(0.0) }, Kind::Box, vec![add, self.chevron(!side.archive)]);
        let mut library = vec![self.nav(Ctl::Archive, &side.icons.library, crate::chrome::LIBRARY, (false, false, false), vec![trailing])];
        let mut library_min = c.lib_pad_top + c.nav_parent_height + c.lib_list_gap;
        if side.archive {
            library.push(el(
                Style { size: tall(c.lib_search_height), padding: pad(c.lib_row_pad_left, c.lib_row_pad_right, 0.0, 0.0), margin: edge(0.0, 0.0, 0.0, c.lib_search_gap), ..row(c.lib_row_gap) },
                Kind::Control(Ctl::Search, Skin::plain(Hover::None, c.lib_row_radius)),
                vec![el(centred(c.side_flag_width, c.side_flag_height), Kind::Box, vec![self.icon(Icon::Search, c.nav_child_icon_size, Ink::Faint)]), el(Style { size: tall(c.lib_search_height), ..grow() }, Kind::Slot(Slot::Search), vec![])],
            ));
            library_min += c.lib_search_height + c.lib_search_gap + c.lib_list_gap;
        }
        let library_content = (side.library.len() as f32 * (c.lib_row_height + c.lib_list_gap) - c.lib_list_gap).max(0.0);
        let list_min = if self.squeezed { 0.0 } else { (c.lib_kept_rows_count as f32 * (c.lib_row_height + c.lib_list_gap) - c.lib_list_gap).min(library_content) };
        let expand = if campaign.is_some() { 0.0 } else { 1.0 };
        library.push(el(Style { flex_basis: length(library_content), flex_grow: expand, flex_shrink: 1.0, min_size: Size { width: auto(), height: length(list_min) }, ..Default::default() }, Kind::Region(Region::Library), vec![]));
        kids.push(el(Style { padding: pad(0.0, 0.0, c.lib_pad_top, 0.0), flex_grow: expand, flex_shrink: 1.0, min_size: Size { width: auto(), height: length(library_min + list_min) }, ..column(c.lib_list_gap) }, Kind::Box, library));
        let mut settings = self.nav(Ctl::Settings, &crate::icon_style::Drawn::Glyph(Icon::Settings, None), crate::chrome::SETTINGS, (side.settings_current, false, true), vec![]);
        settings.style.flex_grow = 1.0;
        settings.style.flex_shrink = 1.0;
        settings.style.min_size.width = length(0.0);
        let mut footer = vec![settings];
        #[cfg(windows)]
        footer.push(self.ghost(Ctl::Recorder, c.gear_size, false, Icon::Recorder, c.gear_glyph_size));
        let update = el(Style { margin: push_right(), size: sq(c.gear_size, c.gear_size), flex_shrink: 0.0, ..Default::default() }, Kind::Slot(Slot::Update), vec![]);
        footer.push(update);
        kids.push(el(Style { padding: pad(0.0, 0.0, c.side_foot_pad_top, 0.0), ..row(c.side_nav_gap) }, Kind::Box, footer));
        let side_el = el(
            Style { size: Size { width: length(side.width), height: percent(1.0) }, padding: pad(c.side_pad_left, c.side_pad_right, 0.0, c.side_pad_bottom), flex_shrink: 0.0, ..column(0.0) },
            Kind::Region(Region::Side),
            kids,
        );
        (zoned(side_el, Zone::Side), pages_content, library_content)
    }

    fn transport(&self, transport: &super::Transport) -> El {
        let c = self.c;
        let play_icon = if transport.playing { Icon::Pause } else { Icon::Play };
        let play = el(centred(c.bar_play_size, c.bar_play_size), Kind::Control(Ctl::Play, Skin::button(scene_controls::Kind::Primary, self.round(c.bar_play_size))), vec![self.icon(play_icon, c.bar_play_glyph_size, Ink::Tint)]);
        let columns: Vec<El> = (1..=super::STEPS).map(|k| el(Style { size: sq(c.speed_step_column, c.speed_group_height), flex_shrink: 0.0, ..Default::default() }, Kind::Step(k), vec![])).collect();
        let group = c.speed_step_column * f32::from(super::STEPS) + c.speed_group_pad_x + c.speed_group_pad_x;
        let steps = el(
            Style { size: sq(group, c.speed_group_height), padding: pad(c.speed_group_pad_x, c.speed_group_pad_x, 0.0, 0.0), margin: edge(c.speed_play_gap, c.speed_rate_gap, 0.0, 0.0), ..row(0.0) },
            Kind::Control(Ctl::Steps, Skin::plain(Hover::None, c.speed_column_radius)),
            columns,
        );
        let (figure, unit) = super::speed_parts(&transport.speed);
        let words = el(
            Style { min_size: Size { width: length(c.bar_speed_min_width), height: auto() }, ..row(c.speed_unit_gap) },
            Kind::Box,
            vec![self.text(figure, c.speed_value_font, Ink::Text), self.text(unit, c.speed_unit_font, Ink::Faint)],
        );
        let speed = el(Style { size: tall(c.bar_speed_height), padding: pad(c.bar_speed_pad_left, c.bar_speed_pad_right, 0.0, 0.0), ..row(c.bar_speed_gap) }, Kind::Control(Ctl::Speed, Skin::plain(Hover::Fill, c.bar_speed_radius)), vec![words, self.chevron(false)]);
        el(Style { size: tall(c.bar_joined_height), padding: pad(c.bar_joined_pad, c.bar_joined_pad, c.bar_joined_pad, c.bar_joined_pad), ..row(0.0) }, Kind::Joined, vec![play, steps, speed])
    }

    fn line_row(&self, transport: Option<&super::Transport>) -> El {
        let c = self.c;
        let mut kids = Vec::new();
        if let Some(transport) = transport {
            let mut joined = self.transport(transport);
            joined.style.margin = edge(0.0, c.line_transport_pad_right, 0.0, 0.0);
            kids.push(joined);
        }
        kids.push(el(Style { size: tall(c.line_height), ..grow() }, Kind::Control(Ctl::Timeline, Skin::plain(Hover::None, 0.0)), vec![]));
        let role = c.side_tally_font;
        let label_width = c.line_zoom_label_min_width.max(self.width("00 Mo", role));
        let label_height = self.line_height(role);
        let span = el(Style { size: sq(label_width, label_height), flex_shrink: 0.0, ..Default::default() }, Kind::Span, vec![]);
        let zoom = vec![self.step(Ctl::ZoomIn, Icon::ZoomIn), span, self.step(Ctl::ZoomOut, Icon::ZoomOut)];
        let room = super::half(c.line_height - label_height) - chrome_controls::metrics::zoom(c).hit;
        let gap = c.line_zoom_gap.min(room.max(0.0));
        kids.push(el(Style { align_items: AlignItems::CENTER, margin: edge(c.line_zoom_pad_left, 0.0, 0.0, 0.0), ..column(gap) }, Kind::Box, zoom));
        el(Style { size: tall(c.line_height), ..row(0.0) }, Kind::Region(Region::Line), kids)
    }

    fn bar(&self, model: &Model, fold: Fold) -> El {
        let c = self.c;
        let slot = scene_controls::chip::shell(c);
        let bar = &model.bar;
        let collapse = self.ghost(Ctl::Collapse, c.bar_ghost_size, false, Icon::Sidebar, c.bar_ghost_glyph_size);
        let mut left = vec![collapse];
        if let Some(chip) = &bar.country {
            let mut kids = Vec::new();
            if let Some(flag) = &chip.flag {
                kids.push(self.flag(flag, slot.flag));
            } else if fold.country || model.timeline.is_none() {
                kids.push(self.icon(Icon::Flag, slot.glyph, Ink::Quiet));
            }
            if !fold.country {
                kids.push(self.fill_text(&chip.title, slot.font, Ink::Text));
                if let Some(note) = &chip.note {
                    kids.push(self.text(note, c.side_caption_font, Ink::Faint));
                }
            }
            kids.push(self.chevron(false));
            left.push(self.chip(Ctl::Country, kids));
        }
        if let Some(history) = &bar.history {
            let mut kids = vec![self.icon(Icon::History, slot.glyph, Ink::Quiet)];
            if !fold.history {
                kids.push(self.fill_text(history, slot.font, Ink::Text));
            }
            kids.push(self.chevron(false));
            left.push(self.chip(Ctl::History, kids));
        }
        if let Some((first, last)) = &bar.breadcrumb {
            if !first.is_empty() && !model.narrow {
                left.push(self.fill_text(first, c.bar_chip_font, Ink::Quiet));
                left.push(self.chevron(true));
            }
            left.push(self.fill_text(last, c.bar_chip_font, Ink::Text));
        }
        let left = el(Style { flex_grow: 1.0, flex_shrink: 1.0, min_size: Size { width: length(0.0), height: auto() }, ..row(c.bar_left_gap) }, Kind::Region(Region::BarLeft), left);
        let mut kids = vec![left];
        let below = model.narrow || fold.transport;
        if let Some(transport) = bar.transport.as_ref().filter(|_| !below) {
            kids.push(self.transport(transport));
        }
        let mut right = Vec::new();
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
            right.push(self.action(Ctl::Tool(tool), icon, (!fold.bare).then(|| super::action_word(bar, Ctl::Tool(tool)))));
        }
        if fold.tools > 0 || fold.aircraft {
            right.push(self.ghost(Ctl::More, c.bar_ghost_size, false, Icon::More, c.bar_icon_size));
        }
        if let Some(chip) = bar.aircraft.as_ref().filter(|_| !fold.aircraft) {
            let mut kids = vec![self.icon(Icon::Plane, slot.glyph, Ink::Quiet), self.fill_text(&chip.title, slot.font, Ink::Text)];
            if let Some(dot) = chip.dot {
                kids.push(el(Style { size: sq(c.aircraft_status_dot_radius + c.aircraft_status_dot_radius, c.aircraft_status_dot_radius + c.aircraft_status_dot_radius), flex_shrink: 0.0, ..Default::default() }, Kind::Dot(dot), vec![]));
            }
            kids.push(self.chevron(false));
            right.push(self.chip(Ctl::Aircraft, kids));
        }
        let mut actions = Vec::new();
        let action = |ctl, icon| self.action(ctl, icon, (!fold.bare).then(|| super::action_word(bar, ctl)));
        match bar.page_actions {
            super::PageActions::None => {}
            super::PageActions::View => {
                actions.push(action(Ctl::ExportPage, Icon::Upload));
                actions.push(action(Ctl::Edit, Icon::Edit));
            }
            super::PageActions::Arranging { dirty, reset } => {
                actions.push(action(Ctl::AddWidget, Icon::Plus));
                if reset {
                    actions.push(action(Ctl::ResetLayout, Icon::Undo));
                }
                actions.push(el(Style { size: sq(self.hairline(), c.bar_sep_height), margin: edge(c.bar_sep_margin_left, c.bar_sep_margin_left, 0.0, 0.0), flex_shrink: 0.0, ..Default::default() }, Kind::Rule, vec![]));
                actions.push(el(
                    Style { size: tall(c.bar_chip_height), padding: pad(c.bar_chip_pad_left, c.bar_chip_pad_right, 0.0, 0.0), ..row(c.bar_chip_gap) },
                    Kind::Control(Ctl::Discard, Skin::plain(Hover::Fill, c.bar_chip_radius)),
                    vec![self.text(crate::arrange::DISCARD, c.bar_chip_font, Ink::Danger)],
                ));
                let mut label = vec![self.icon(Icon::Check, c.bar_icon_size, Ink::Tint), self.text(crate::arrange::DONE, c.bar_chip_font, Ink::Tint)];
                if dirty {
                    label.push(el(Style { size: sq(c.dirty_dot_size, c.dirty_dot_size), flex_shrink: 0.0, ..Default::default() }, Kind::Dot(super::Dot::Unsaved), vec![]));
                }
                let done = el(Style { size: tall(c.bar_chip_height), padding: pad(c.bar_chip_pad_left, c.bar_chip_pad_right, 0.0, 0.0), ..row(c.bar_chip_gap) }, Kind::Control(Ctl::Done, Skin::plain(Hover::Fill, c.bar_chip_radius)), label);
                let sep = el(Style { size: sq(self.hairline(), c.bar_sep_height), flex_shrink: 0.0, ..Default::default() }, Kind::Rule, vec![]);
                let menu = el(centred(c.bar_chip_height, c.bar_chip_height), Kind::Control(Ctl::DoneMenu, Skin::plain(Hover::Fill, c.bar_chip_radius)), vec![self.icon(Icon::ChevronDown, c.side_chev_size, Ink::Tint)]);
                actions.push(el(Style { size: tall(c.bar_chip_height), ..row(0.0) }, Kind::Split, vec![done, sep, menu]));
            }
        }
        if !actions.is_empty() {
            right.push(el(Style { flex_shrink: 0.0, ..row(c.bar_stub_gap) }, Kind::Region(Region::Actions), actions));
        }
        if let Some(note) = &bar.note {
            let m = scene_controls::chip::shell(c);
            let lead = match note.progress {
                Some(progress) => el(Style { size: sq(c.bar_ring_size, c.bar_ring_size), flex_shrink: 0.0, ..Default::default() }, Kind::Ring(progress), vec![]),
                None => self.icon(Icon::Clock, slot.glyph, Ink::Quiet),
            };
            let style = Style { size: tall(m.height), max_size: Size { width: length(c.bar_chip_max_width), height: auto() }, padding: pad(m.pad_left, m.pad_right, 0.0, 0.0), flex_shrink: 1.0, min_size: Size { width: length(m.height), height: auto() }, ..row(m.gap) };
            right.push(el(style, Kind::Region(Region::Note), vec![lead, self.fill_text(&note.title, slot.font, Ink::Quiet)]));
        }
        if let Some(chip) = &bar.exporting {
            let lead = match chip.progress {
                Some(progress) => el(Style { size: sq(c.bar_ring_size, c.bar_ring_size), flex_shrink: 0.0, ..Default::default() }, Kind::Ring(progress), vec![]),
                None => self.icon(Icon::Download, slot.glyph, Ink::Accent),
            };
            right.push(self.chip(Ctl::Exporting, vec![lead, self.fill_text(&chip.title, slot.font, Ink::Text)]));
        }
        if bar.agent.is_some() {
            right.push(self.chip(Ctl::Agent, vec![self.fill_text(super::input::AGENT_CHIP, c.bar_chip_font, Ink::Accent)]));
        }
        if let Some((worst, _)) = bar.notices {
            right.push(self.inked_ghost(Ctl::Notices, c.bar_ghost_size, false, (Icon::Alert, Ink::Notice(worst)), c.bar_icon_size));
        }
        let clear = c.caption_width * CAPTIONS as f32 - c.bar_pad_right;
        kids.push(el(Style { justify_content: JustifyContent::FLEX_END, padding: pad(0.0, clear.max(0.0), 0.0, 0.0), flex_grow: 1.0, flex_shrink: 1.0, flex_basis: length(0.0), ..row(c.bar_stub_gap) }, Kind::Region(Region::BarRight), right));
        let bar_row = el(Style { size: tall(c.bar_row_height), ..row(0.0) }, Kind::Region(Region::BarRow), kids);
        let mut column_kids = vec![bar_row];
        if bar.transport.is_some() {
            column_kids.push(self.line_row(bar.transport.as_ref().filter(|_| below)));
        }
        column_kids.push(el(Style { size: tall(self.hairline()), flex_shrink: 0.0, ..Default::default() }, Kind::Box, vec![]));
        let inner = el(Style { padding: pad(c.bar_pad_left, c.bar_pad_right, 0.0, 0.0), ..column(0.0) }, Kind::Region(Region::Bar), column_kids);
        let main = el(Style { flex_grow: 1.0, ..Default::default() }, Kind::Region(Region::Main), vec![]);
        zoned(el(Style { flex_grow: 1.0, flex_shrink: 1.0, flex_basis: length(0.0), min_size: Size { width: length(0.0), height: auto() }, ..column(0.0) }, Kind::Box, vec![inner, main]), Zone::Bar)
    }

    fn chip(&self, ctl: Ctl, kids: Vec<El>) -> El {
        let c = self.c;
        let m = scene_controls::chip::shell(c);
        el(
            Style { size: tall(m.height), max_size: Size { width: length(c.bar_chip_max_width), height: auto() }, padding: pad(m.pad_left, m.pad_right, 0.0, 0.0), min_size: Size { width: length(m.height), height: auto() }, ..row(m.gap) },
            Kind::Control(ctl, Skin::button(scene_controls::Kind::Secondary, m.radius)),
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

fn docked_width(side: &super::Side) -> f32 {
    (side.width * side.shown.clamp(0.0, 1.0)).round()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fold {
    pub bare: bool,
    pub tools: usize,
    pub aircraft: bool,
    pub history: bool,
    pub country: bool,
    pub transport: bool,
}

fn shell(b: &Builder<'_>, model: &Model, size: (f32, f32), fold: Fold) -> (Vec<Placed>, (f32, f32)) {
    let mut root_kids = Vec::new();
    let mut contents = (0.0, 0.0);
    if let Some(side) = model.side.as_ref().filter(|side| side.float == Float::Docked && docked_width(side) >= 1.0) {
        let (mut el_side, pages, library) = b.sidebar(side, model.brand);
        contents = (pages, library);
        let shown = docked_width(side);
        el_side.style.margin = edge(shown - side.width, 0.0, 0.0, 0.0);
        root_kids.push(zoned(el(Style { size: Size { width: length(shown), height: percent(1.0) }, flex_shrink: 0.0, ..Default::default() }, Kind::Box, vec![el_side]), Zone::Side));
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
    let joined = items.iter().find(|p| p.kind == Kind::Joined && p.parent == Some(row)).map_or(0.0, |p| p.rect.width() + c.bar_left_gap);
    let clear = c.caption_width * CAPTIONS as f32 - c.bar_pad_right;
    content_width(items, left) + joined + content_width(items, right) + clear.max(0.0) + c.bar_left_gap - items[row].rect.width()
}

fn centred_left(items: &[Placed], row: usize, pill: Rect) -> f32 {
    let bar = items[row].parent.map_or(items[row].rect, |at| items[at].rect);
    super::mid(bar.x0, bar.x1) - super::half(pill.width())
}

fn pill_gaps(items: &[Placed], c: &ChromeStyle) -> Option<(f32, f32)> {
    let row = region(items, 0, Region::BarRow)?;
    let pill = items.iter().find(|p| p.kind == Kind::Joined && p.parent == Some(row))?;
    let left = region(items, 0, Region::BarLeft)?;
    let right = region(items, 0, Region::BarRight)?;
    let clear = (c.caption_width * CAPTIONS as f32 - c.bar_pad_right).max(0.0);
    let start = centred_left(items, row, pill.rect);
    let end = start + pill.rect.width();
    Some((start - items[left].rect.x0 - content_width(items, left), items[right].rect.x1 - clear - content_width(items, right) - end))
}

fn play_at(items: &[Placed], gap: f32) -> Option<Rect> {
    let mut items = items.to_vec();
    centre_joined(&mut items, gap);
    items.iter().find(|p| matches!(p.kind, Kind::Control(Ctl::Play, _))).map(|p| p.rect)
}

fn words_move_play(b: &Builder<'_>, model: &Model, size: (f32, f32), items: &[Placed]) -> bool {
    let mut alone = model.clone();
    (alone.bar.page_actions, alone.bar.tools) = (super::PageActions::None, None);
    play_at(items, b.c.bar_left_gap) != play_at(&shell(b, &alone, size, Fold::default()).0, b.c.bar_left_gap)
}

pub fn lay_out(model: &Model, size: (f32, f32), tokens: &Tokens, c: &ChromeStyle, text: &dyn TextMeasure, scroll: &Scroll, analytics_rule: bool) -> Laid {
    if model.full_screen {
        let whole = Rect::new(0.0, 0.0, size.0, size.1);
        return Laid { size, bar: Rect::new(0.0, 0.0, size.0, 0.0), main: whole, ..Laid::default() };
    }
    let mut b = Builder { tokens, c, text, squeezed: false };
    let docked = model.side.as_ref().filter(|side| side.float == Float::Docked && docked_width(side) >= 1.0);
    let (mut items, mut contents) = shell(&b, model, size, Fold::default());
    if docked.is_some() && settings_below(&items, 0, size.1) {
        b.squeezed = true;
        (items, contents) = shell(&b, model, size, Fold::default());
    }
    let mut fold = Fold::default();
    let list = model.bar.tools.as_ref().map(super::Tools::list).unwrap_or_default();
    if deficit(&items, c) >= 1.0 || words_move_play(&b, model, size, &items) {
        fold.bare = true;
        (items, contents) = shell(&b, model, size, fold);
    }
    if list.len() > 1 || model.bar.aircraft.is_some() {
        let crowded = |items: &[Placed]| pill_gaps(items, c).map_or_else(|| deficit(items, c) >= 1.0, |(_, right)| right < c.bar_left_gap);
        // Move complete tool groups into More, keeping Settings within reach.
        for keep in (1..list.len()).rev() {
            if keep > 1 && list[keep - 1].group() == list[keep].group() {
                continue;
            }
            if !crowded(&items) {
                break;
            }
            fold.tools = list.len() - keep;
            (items, contents) = shell(&b, model, size, fold);
        }
        if model.bar.aircraft.is_some() && crowded(&items) {
            fold.aircraft = true;
            (items, contents) = shell(&b, model, size, fold);
        }
    }
    loop {
        let history = !fold.history && model.bar.history.is_some();
        let country = !fold.country && model.bar.country.is_some();
        let crowded = (history || country) && pill_gaps(&items, c).is_some_and(|(left, _)| left < c.bar_left_gap);
        if !crowded && deficit(&items, c) < 1.0 {
            break;
        }
        if history {
            fold.history = true;
        } else if country {
            fold.country = true;
        } else if !fold.transport && !model.narrow && model.bar.transport.is_some() {
            fold.transport = true;
            fold.history = false;
            fold.country = false;
        } else {
            break;
        }
        (items, contents) = shell(&b, model, size, fold);
    }
    let folded = list[list.len() - fold.tools..].to_vec();
    let mut laid = Laid { size, folded, aircraft_folded: fold.aircraft, ..Laid::default() };
    let side_box = docked.and_then(|_| region(&items, 0, Region::Side));
    if let (Some(side), Some(at)) = (docked, side_box) {
        let shown = docked_width(side);
        let visible = Rect::new(0.0, 0.0, shown, size.1);
        if shown < side.width {
            for placed in items.iter_mut().filter(|p| p.zone == Zone::Side) {
                placed.clip = Some(placed.clip.map_or(visible, |clip| intersect(clip, visible)));
            }
        }
        laid.side = Some(intersect(items[at].rect, visible));
    }
    laid.bar = region(&items, 0, Region::Bar).map_or_else(|| Rect::new(0.0, 0.0, size.0, 0.0), |at| items[at].rect);
    laid.main = region(&items, 0, Region::Main).map_or_else(|| Rect::new(laid.bar.x0, laid.bar.y1, size.0, size.1), |at| items[at].rect);
    laid.line = items.iter().find(|p| matches!(p.kind, Kind::Control(Ctl::Timeline, _))).map(|p| p.rect);
    if (analytics_rule && laid.line.is_some()) || model.timeline.is_none() {
        laid.rule = Some(Rect::new(laid.main.x0, laid.main.y0 - b.hairline(), laid.main.x1, laid.main.y0));
    }
    centre_joined(&mut items, c.bar_left_gap);
    if let (Some(side), Some(at)) = (docked, side_box) {
        lay_lists(&b, side, &mut items, at, contents, scroll, &mut laid);
    }
    if let Some(side) = model.side.as_ref().filter(|side| side.floating()) {
        let shown = side.shown.clamp(0.0, 1.0);
        if side.float == Float::Over {
            laid.scrim = Some((Rect::new(0.0, 0.0, size.0, size.1), shown));
            items.push(Placed { kind: Kind::Control(Ctl::Scrim, Skin::plain(Hover::None, 0.0)), rect: Rect::new(0.0, 0.0, size.0, size.1), zone: Zone::Side, owner: Some(items.len()), parent: None, clip: None });
        }
        let (start, room) = (items.len(), (side.width.min(size.0), size.1));
        let mut lists = place_side(&b, side, model.brand, room, &mut items);
        if !b.squeezed && settings_below(&items, start, size.1) {
            items.truncate(start);
            lists = place_side(&Builder { squeezed: true, ..b }, side, model.brand, room, &mut items);
        }
        laid.side = region(&items, start, Region::Side).map(|at| items[at].rect);
        laid.peeking = side.float == Float::Peek;
        lay_lists(&b, side, &mut items, start, lists, scroll, &mut laid);
        let dx = ((shown - 1.0) * room.0).round();
        if dx != 0.0 {
            for placed in &mut items[start..] {
                placed.rect = placed.rect.translate(dx, 0.0);
                placed.clip = placed.clip.map(|clip| clip.translate(dx, 0.0));
            }
            laid.side = laid.side.map(|side| side.translate(dx, 0.0));
            laid.pages = laid.pages.map(|(rect, content)| (rect.translate(dx, 0.0), content));
            laid.pages_clip = laid.pages_clip.map(|(rect, clip, radius)| (rect.translate(dx, 0.0), clip.translate(dx, 0.0), radius));
            laid.library = laid.library.map(|(rect, content)| (rect.translate(dx, 0.0), content));
            laid.tint = laid.tint.map(|(rect, clip)| (rect.translate(dx, 0.0), clip.translate(dx, 0.0)));
        }
    }
    if let Some(was) = model.bar.actions_was {
        let mut old = model.clone();
        old.bar.page_actions = was;
        old.bar.actions_was = None;
        let old_items = lay_out(&old, size, tokens, c, text, scroll, analytics_rule).items;
        laid.leaving = region(&old_items, 0, Region::Actions).map(|root| subtree(&old_items, root)).unwrap_or_default();
    }
    laid.items = items;
    laid
}

fn subtree(items: &[Placed], root: usize) -> Vec<Placed> {
    let kept: Vec<usize> = (0..items.len()).filter(|&at| at == root || ancestor(items, at, root)).collect();
    let moved = |at: Option<usize>| at.and_then(|at| kept.iter().position(|&k| k == at));
    kept.iter().map(|&at| Placed { parent: moved(items[at].parent), owner: moved(items[at].owner), ..items[at].clone() }).collect()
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

fn centre_joined(items: &mut [Placed], gap: f32) {
    let Some(joined) = items.iter().position(|p| p.kind == Kind::Joined && p.zone == Zone::Bar) else { return };
    let Some(row_at) = items[joined].parent.filter(|&row| items[row].kind == Kind::Region(Region::BarRow)) else { return };
    let row = items[row_at].rect;
    let j = items[joined].rect;
    let wanted = centred_left(items, row_at, j) - j.x0;
    let shown: Vec<Rect> = items.iter().enumerate().filter(|(at, q)| *at != joined && !matches!(q.kind, Kind::Box | Kind::Region(_)) && ancestor(items, *at, row_at)).map(|(_, q)| q.rect).collect();
    let left_end = shown.iter().filter(|r| r.x1 <= j.x0).map(|r| r.x1).fold(row.x0, f32::max);
    let right_start = shown.iter().filter(|r| r.x0 >= j.x1).map(|r| r.x0).fold(row.x1, f32::min);
    let least = left_end + gap - j.x0;
    let off = wanted.clamp(least, (right_start - gap - j.x1).max(least));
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

fn rail_beside(region: Rect, (scroll, extent): (f32, f32), items: &mut Vec<Placed>) {
    if (extent - region.height()).round() > 0.0 {
        items.push(Placed { kind: Kind::Rail { scroll, extent }, rect: region, zone: Zone::Side, owner: None, parent: None, clip: None });
    }
}

fn lay_lists(b: &Builder<'_>, side: &super::Side, items: &mut Vec<Placed>, from: usize, contents: (f32, f32), scroll: &Scroll, laid: &mut Laid) {
    let c = b.c;
    let clip_of = |region: Rect, items: &[Placed], at: usize| items[at].clip.map_or(region, |clip| intersect(region, clip));
    if contents.0 > 0.0
        && let Some(region_at) = region(items, from, Region::Pages)
    {
        let region = items[region_at].rect;
        let clip = clip_of(region, items, region_at);
        let max = (contents.0 - region.height()).max(0.0);
        let offset = scroll.pages.clamp(0.0, max);
        laid.pages = Some((region, contents.0));
        laid.pages_clip = Some((region, clip, offset));
        let step = c.nav_child_height + c.side_nav_gap;
        let x = region.x0 + c.nav_child_indent;
        if let Some(at) = side.tint_at {
            let y = region.y0 + c.nav_children_pad_top + at * step - offset;
            laid.tint = Some((Rect::new(x, y, region.x1, y + c.nav_child_height), clip));
        }
        for (at, page) in side.pages.iter().enumerate() {
            let y = region.y0 + c.nav_children_pad_top + at as f32 * step - offset;
            if y + step < region.y0 || y > region.y1 {
                continue;
            }
            let ink = if page.current { Ink::Accent } else { Ink::Faint };
            let tally = b.tally(&page.count.to_string(), ink);
            let extra = if page.unsaved {
                let mut mark = b.icon(Icon::Alert, c.nav_child_icon_size, Ink::Notice(crate::components::Severity::Warning));
                mark.style.margin = push_right();
                vec![mark, Builder::tally_beside(tally)]
            } else {
                vec![tally]
            };
            let mut row = b.nav(Ctl::Page(at), &page.icon, &page.label, (page.current, true, side.tint_at.is_none()), extra);
            if page.renaming {
                let role = if page.current { c.nav_child_current_font } else { c.nav_child_font };
                row.children[1] = el(Style { size: tall(b.line_height(role)), ..grow() }, Kind::Slot(Slot::PageName(at)), vec![]);
            }
            place(row, (x, y), (region.x1 - x, c.nav_child_height), Zone::Side, Some(clip), items);
        }
        rail_beside(region, (offset, contents.0), items);
    }
    if contents.1 > 0.0
        && let Some(region_at) = region(items, from, Region::Library)
    {
        let region = items[region_at].rect;
        let clip = clip_of(region, items, region_at);
        let max = (contents.1 - region.height()).max(0.0);
        let offset = scroll.library.clamp(0.0, max);
        laid.library = Some((region, contents.1));
        let step = c.lib_row_height + c.lib_list_gap;
        let start = (offset / step).floor() as usize;
        for (at, line) in side.library.iter().enumerate().skip(start) {
            let y = region.y0 + at as f32 * step - offset;
            if y > region.y1 {
                break;
            }
            laid.loading_upgrade |= matches!(line, LibLine::Row(row) if row.upgrade.is_some_and(|upgrade| upgrade.progress.is_none()));
            place(b.library_line(at, line), (region.x0, y), (region.width(), c.lib_row_height), Zone::Side, Some(clip), items);
        }
        rail_beside(region, (offset, contents.1), items);
    }
}

pub fn rail(laid: &Laid, width: f32) -> Option<Rect> {
    laid.side.filter(|_| !laid.floating()).map(|side| Rect::new(side.x1 - width, side.y0, side.x1, side.y1))
}

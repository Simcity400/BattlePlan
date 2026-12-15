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
    pub edge: Option<Rect>,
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
            crate::icon_style::Drawn::Glyph(icon, own) => self.icon(*icon, glyph, own.map_or(if current { Ink::Text } else { Ink::Quiet }, Ink::Own)),
            crate::icon_style::Drawn::Image(art) => el(Style { size: sq(glyph, glyph), flex_shrink: 0.0, ..Default::default() }, Kind::Art { art: art.clone() }, vec![]),
        };
        let mut kids = vec![lead, self.fill_text(label, role, Ink::Text)];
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
        if !trailing.is_empty() {
            kids.push(el(Style { margin: push_right(), ..row(0.0) }, Kind::Box, trailing));
        }
        let skin = if entry.current { Skin::tinted(c.lib_row_radius) } else { Skin::plain(Hover::Glow, c.lib_row_radius) };
        el(Style { size: tall(c.lib_row_height), padding: pad(c.lib_row_pad_left, c.lib_row_pad_right, 0.0, 0.0), ..row(c.lib_row_gap) }, Kind::Control(Ctl::Line(at), skin), kids)
    }

    fn library_line(&self, at: usize, line: &LibLine, width: f32) -> El {
        let c = self.c;
        match line {
            LibLine::Row(row) => self.library_row(at, row),
            LibLine::Upgrade { progress, .. } => {
                let title = crate::chrome::UPGRADING_SAVE_FORMAT;
                let font = c.side_caption_font;
                let space = width - c.lib_row_pad_left - c.lib_row_pad_right;
                let mut labels = vec![self.fill_text(title, font, Ink::Quiet)];
                if let Some(fraction) = progress
                    && self.width(title, font) + c.lib_row_gap + self.width("100%", c.side_tally_font) <= space
                {
                    let mut percent = self.text(&super::percentage(*fraction), c.side_tally_font, Ink::Quiet);
                    percent.style.margin = push_right();
                    labels.push(percent);
                }
                let caption = el(row(0.0), Kind::Box, labels);
                let bar = el(Style { size: tall(c.slider_track_height), flex_shrink: 0.0, ..Default::default() }, Kind::Upgrade(*progress), vec![]);
                let style = Style {
                    size: tall(c.lib_row_height),
                    padding: pad(c.lib_row_pad_left, c.lib_row_pad_right, 0.0, 0.0),
                    justify_content: JustifyContent::CENTER,
                    ..column(c.lib_list_gap)
                };
                el(style, Kind::Control(Ctl::Line(at), Skin::plain(Hover::None, c.lib_row_radius)), vec![caption, bar])
            }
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

    fn head_height(&self) -> f32 {
        self.c.bar_row_height + self.c.line_height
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

    fn sidebar(&self, side: &super::Side, brand: Option<scene_marks::ArtId>, head: f32) -> (El, f32, f32) {
        let c = self.c;
        let brand = el(
            Style { size: tall(c.bar_row_height), padding: pad(c.side_brand_pad_left, 0.0, 0.0, 0.0), ..row(c.side_brand_gap) },
            Kind::Box,
            vec![el(centred(c.side_brand_tile_size, c.side_brand_tile_size), Kind::Brand(brand), vec![]), self.text(crate::chrome::app_name(), c.side_brand_font, Ink::Text)],
        );
        let mut top = vec![brand];
        if let Some(chip) = side.campaign.as_ref().filter(|_| !side.archive) {
            top.push(el(Style { flex_grow: 1.0, justify_content: JustifyContent::CENTER, ..column(0.0) }, Kind::Box, vec![self.campaign_head(chip, side.width)]));
        }
        let head = if side.archive { c.bar_row_height } else { head };
        let mut kids = vec![el(Style { size: tall(head), ..column(0.0) }, Kind::Box, top)];
        kids.push(el(Style { size: tall(self.hairline() + c.side_head_gap), flex_shrink: 0.0, ..Default::default() }, Kind::Box, vec![]));
        let mut pages_content = 0.0;
        if !side.archive {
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
        }
        if !side.archive {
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
        let expand = if side.archive { 1.0 } else { 0.0 };
        library.push(el(Style { flex_basis: length(library_content), flex_grow: expand, flex_shrink: 1.0, min_size: Size { width: auto(), height: length(list_min) }, ..Default::default() }, Kind::Region(Region::Library), vec![]));
        kids.push(el(Style { padding: pad(0.0, 0.0, c.lib_pad_top, 0.0), flex_grow: expand, flex_shrink: 1.0, min_size: Size { width: auto(), height: length(library_min + list_min) }, ..column(c.lib_list_gap) }, Kind::Box, library));
        let settings = self.ghost(Ctl::Settings, c.gear_size, false, Icon::Settings, c.gear_glyph_size);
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
                actions.push(action(Ctl::Edit, Icon::Edit));
                actions.push(action(Ctl::ExportPage, Icon::Upload));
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
        column_kids.push(self.line_row(bar.transport.as_ref().filter(|_| below)));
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
        let (mut el_side, pages, library) = b.sidebar(side, model.brand, b.head_height());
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
    let mut folded = Vec::new();
    let mut aircraft_folded = false;
    let mut fold = Fold::default();
    let list = model.bar.tools.as_ref().map(super::Tools::list).unwrap_or_default();
    if deficit(&items, c) >= 1.0 || words_move_play(&b, model, size, &items) {
        fold.bare = true;
        (items, contents) = shell(&b, model, size, fold);
    }
    if deficit(&items, c) >= 1.0 && (list.len() > 1 || model.bar.aircraft.is_some()) {
        fold.tools = list.len().saturating_sub(1);
        (items, contents) = shell(&b, model, size, fold);
        if deficit(&items, c) >= 1.0 && model.bar.aircraft.is_some() {
            fold.aircraft = true;
            (items, contents) = shell(&b, model, size, fold);
        }
        folded = list[list.len() - fold.tools..].to_vec();
        aircraft_folded = fold.aircraft;
    }
    while deficit(&items, c) >= 1.0 {
        if !fold.history && model.bar.history.is_some() {
            fold.history = true;
        } else if !fold.country && model.bar.country.is_some() {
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
    let mut laid = Laid { size, folded, aircraft_folded, ..Laid::default() };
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
    laid.edge = laid.side.map(|side| Rect::new(side.x1 - b.hairline(), (laid.main.y0 - b.hairline()).max(side.y0), side.x1, side.y1));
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
        let head = b.head_height();
        let mut lists = place_side(&b, side, (model.brand, head), room, &mut items);
        if !b.squeezed && settings_below(&items, start, size.1) {
            items.truncate(start);
            lists = place_side(&Builder { squeezed: true, ..b }, side, (model.brand, head), room, &mut items);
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

fn place_side(b: &Builder<'_>, side: &super::Side, (brand, head): (Option<scene_marks::ArtId>, f32), room: (f32, f32), items: &mut Vec<Placed>) -> (f32, f32) {
    let (el, pages, library) = b.sidebar(side, brand, head);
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
    let Some(play) = items.iter().position(|p| matches!(p.kind, Kind::Control(Ctl::Play, _))) else { return };
    let Some(row_at) = items[joined].parent.filter(|&row| items[row].kind == Kind::Region(Region::BarRow)) else { return };
    let row = items[row_at].rect;
    let (j, p) = (items[joined].rect, items[play].rect);
    let wanted = super::mid(row.x0, row.x1) - super::mid(p.x0, p.x1);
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
            let ink = if page.current { Ink::Text } else { Ink::Faint };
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
            laid.loading_upgrade |= matches!(line, LibLine::Upgrade { progress: None, .. });
            place(b.library_line(at, line, region.width()), (region.x0, y), (region.width(), c.lib_row_height), Zone::Side, Some(clip), items);
        }
        rail_beside(region, (offset, contents.1), items);
    }
}

pub fn rail(laid: &Laid, width: f32) -> Option<Rect> {
    laid.side.filter(|_| !laid.floating()).map(|side| Rect::new(side.x1 - width, side.y0, side.x1, side.y1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_state::app::Location;
    use crate::frame::{Bar, CampaignChip, Float, LibLine, PageRow, Row, Side, Timeline, Transport, line};
    use scene_style::{FamilyStyles, Mode, Scale, Theme};

    struct Mono;

    impl TextMeasure for Mono {
        fn shape(&self, text: &str, style: &scene_style::TypeStyle, _: Option<f32>) -> scene_marks::ShapedText {
            scene_marks::ShapedText { width: text.chars().count() as f32 * style.size * 0.55, ascent: style.size * 0.8, descent: style.size * 0.2, ..Default::default() }
        }
    }

    const SPAIN: &str = "SPR 1936–1943 (Multiplayer)";

    fn row(at: usize, current: bool) -> LibLine {
        LibLine::Row(Box::new(Row {
            lead: Lead::Icon(Icon::File),
            title: format!("Campaign {at}"),
            spoken: format!("Show Campaign {at}"),
            hover: None,
            current,
            enter: Enter::Open(format!("c{at}.battleplan").into()),
            close: current.then(|| (app_state::session::Role(0), "Close".to_owned())),
            edit: None,
            renaming: false,
        }))
    }

    fn side(width: f32, float: Float, pages: usize, library: usize, location: Location) -> Side {
        Side {
            width,
            range: (200.0, 400.0),
            shown: 1.0,
            float,
            campaign: Some(CampaignChip { title: SPAIN.into(), mods: Some("1 Mod".into()), flag: Some(Art::missing("SPR", "a test flag")) }),
            archive: false,
            tint_at: None,
            map_current: location == Location::Map,
            analytics_open: true,
            pages: (0..pages).map(|at| PageRow { id: app_state::layout::PageId(format!("p{at}")), icon: crate::icon_style::Drawn::Glyph(Icon::Grid, None), label: format!("Page {at}"), count: at, unsaved: false, current: at == 0, renaming: false }).collect(),
            library: (0..library).map(|at| row(at, at == 0)).collect(),
            sole: None,
            settings_current: false,
            icons: crate::frame::SideIcons::default(),
        }
    }

    fn model(location: Location, pages: usize, library: usize, peeking: bool) -> Model {
        let float = if peeking { Float::Peek } else { Float::Docked };
        Model {
            location,
            side: Some(side(268.0, float, pages, library, location)),
            narrow: false,
            bar: Bar {
                sidebar_shown: !peeking,
                breadcrumb: None,
                country: Some(crate::frame::CountryChip { title: "Nationalist Spain".into(), note: None, flag: None, spoken: "Nationalist Spain".into(), open: false }),
                transport: Some(Transport { playing: false, can_play: true, open: true, speed: "1 day/s".into(), speed_name: app_state::speeds::Surface::Pages.speed_name(), speed_open: false, paused_by: 0.0, speed_was: None, steps: steps() }),
                history: Some("Main History".into()),
                page_actions: if location == Location::Analytics { crate::frame::PageActions::View } else { crate::frame::PageActions::None },
                aircraft: None,
                note: None,
                exporting: None,
                agent: None,
                notices: None,
                actions_shown: 1.0,
                actions_was: None,
                tools: (location == Location::Map).then(|| crate::frame::Tools { restart: false, popout: Some(false), full_screen: true, camera: Some((0, true)), overlays: false, export: true, muted: Some(false), pane_cut: None }),
            },
            timeline: Some(Timeline { extent: line::Extent { first: 0.0, last: 10_000.0 }, position: 500.0, drawn: 500.0, gaps: Vec::new(), loads: vec![(4_000.0, "14 Apr 1939 · Loaded A Save".into())], enabled: true, playing: false, dim: 0.0, key: 1 }),
            maximised: false,
            full_screen: false,
            brand: None,
        }
    }

    fn steps() -> crate::frame::Steps {
        crate::frame::Steps { level: Some(1), filled: 1.0, hovers: [1, 2, 3, 4, 5].map(|n| format!("Page Speed {n}")), missing: None, spoken: "Page Speed 1, 1 day/s".into() }
    }

    fn narrow(location: Location, over: bool) -> Model {
        let mut m = model(location, 9, 3, false);
        m.narrow = true;
        m.bar.sidebar_shown = false;
        m.side = over.then(|| side(232.0, Float::Over, 9, 3, location));
        m
    }

    fn styles() -> (Tokens, FamilyStyles) {
        let scale = Scale::new(1.0).expect("a unit scale");
        (Tokens::resolve(Theme::built_in(Mode::Light), scale), FamilyStyles::at(scale))
    }

    fn laid(model: &Model, size: (f32, f32), scroll: &Scroll) -> Laid {
        let (tokens, styles) = styles();
        lay_out(model, size, &tokens, &styles.chrome, &Mono, scroll, true)
    }

    fn chrome() -> ChromeStyle {
        styles().1.chrome
    }

    fn in_bar_zone(l: &Laid, at: usize) -> bool {
        l.items[at].zone == Zone::Bar
    }

    fn apart(a: Rect, b: Rect) -> bool {
        a.x1 <= b.x0 + 0.5 || b.x1 <= a.x0 + 0.5 || a.y1 <= b.y0 + 0.5 || b.y1 <= a.y0 + 0.5
    }

    fn captions(l: &Laid) -> Vec<Rect> {
        [Ctl::Minimise, Ctl::Maximise, Ctl::CloseWindow].iter().map(|ctl| l.rect_of(*ctl).expect("window buttons")).collect()
    }

    fn label_of(l: &Laid, ctl: Ctl) -> Option<(String, Rect)> {
        let owner = l.items.iter().position(|p| matches!(p.kind, Kind::Control(at, _) if at == ctl))?;
        l.items.iter().find_map(|p| match &p.kind {
            Kind::Text { text, .. } if p.owner == Some(owner) => Some((text.clone(), p.rect)),
            _ => None,
        })
    }

    #[test]
    fn the_shell_splits_into_sidebar_bar_and_a_main_view_below_the_timeline_with_a_rule() {
        let m = model(Location::Analytics, 7, 4, false);
        let l = laid(&m, (1600.0, 1000.0), &Scroll::default());
        let side = l.side.expect("a docked sidebar");
        assert_eq!((side.x0, side.width()), (0.0, 268.0));
        assert_eq!(l.bar.x0, side.x1, "the bar starts where the sidebar ends");
        let line = l.line.expect("a timeline");
        assert!(line.y0 >= l.rect_of(Ctl::Play).expect("play").y1, "the timeline is under the top bar row");
        assert_eq!(l.rule.map(|rule| rule.y1), Some(l.main.y0));
        let edge = l.edge.expect("a docked sidebar has an edge");
        let rule = l.rule.expect("a rule under the bar");
        assert_eq!((edge.x1, edge.y0, edge.y1), (l.main.x0, rule.y0, side.y1), "the sidebar's edge starts at the bar's rule and ends where the main view starts, so the sidebar's head is open to the bar");
        assert!(!l.items.iter().any(|p| p.kind == Kind::Rule && p.zone == Zone::Side && p.rect.y0 <= l.main.y0), "no line runs under the campaign");
        assert_eq!(captions(&l)[2].x1, 1600.0, "the window buttons sit flush with the window's right edge");
        let play = l.rect_of(Ctl::Play).expect("play");
        let mid = (l.bar.x0 + l.bar.x1) * 0.5;
        assert!((play.centre().x - mid).abs() < 2.0, "play sits in the middle of the bar: {} vs {mid}", play.centre().x);
    }

    #[test]
    fn the_window_buttons_fill_the_bar_row_on_its_centre_line_and_bar_and_timeline_meet_the_sidebar_head() {
        let c = chrome();
        let m = model(Location::Analytics, 7, 4, false);
        let l = laid(&m, (1600.0, 1000.0), &Scroll::default());
        let chip = l.rect_of(Ctl::Country).expect("the country chip");
        for caption in captions(&l) {
            assert_eq!((caption.y0, caption.height()), (0.0, c.bar_row_height), "each window button is the bar row's full height: {caption:?}");
            assert!((caption.centre().y - chip.centre().y).abs() < 0.5, "and shares the chips' centre line: {caption:?} {chip:?}");
        }
        let head = c.bar_row_height + c.line_height;
        assert_eq!(l.main.y0 - l.rule.expect("a rule").height(), head, "bar and timeline together are the sidebar head's height");
    }

    #[test]
    fn at_800_px_nothing_in_the_bar_overlaps_and_play_and_speed_join_the_timeline_row() {
        for over in [false, true] {
            let m = narrow(Location::Analytics, over);
            let l = laid(&m, (800.0, 900.0), &Scroll::default());
            let line_row = l.items.iter().find(|p| p.kind == Kind::Region(Region::Line)).expect("a timeline row").rect;
            for ctl in [Ctl::Play, Ctl::Speed] {
                let rect = l.rect_of(ctl).unwrap_or_else(|| panic!("{ctl:?} is shown"));
                assert!(rect.y0 >= line_row.y0 - 0.5 && rect.y1 <= line_row.y1 + 0.5, "over {over}: {ctl:?} lies in the timeline row: {rect:?} {line_row:?}");
            }
            let bar: Vec<(Ctl, Rect)> = l.controls().filter(|(at, ctl, ..)| in_bar_zone(&l, *at) && !matches!(ctl, Ctl::Timeline)).map(|(_, ctl, _, rect, _)| (ctl, rect)).collect();
            for (k, (a, ra)) in bar.iter().enumerate() {
                for (b, rb) in &bar[k + 1..] {
                    let nested = matches!((a, b), (Ctl::Done, Ctl::DoneMenu) | (Ctl::DoneMenu, Ctl::Done));
                    assert!(nested || apart(*ra, *rb), "over {over}: {a:?} {ra:?} and {b:?} {rb:?} overlap");
                }
                for caption in captions(&l) {
                    assert!(apart(*ra, caption), "over {over}: {a:?} {ra:?} lies under the window buttons {caption:?}");
                }
            }
            for (ctl, text) in [(Ctl::Country, "Nationalist Spain"), (Ctl::History, "Main History")] {
                let (shown, rect) = label_of(&l, ctl).unwrap_or_else(|| panic!("{ctl:?} keeps its label"));
                let (tokens, styles) = styles();
                let full = Mono.width(text, &tokens.type_scale.get(styles.chrome.bar_chip_font)).ceil();
                assert!(shown == text && rect.width() >= full - 0.5, "over {over}: {ctl:?} shows its whole name: {rect:?} for {full}");
            }
            let collapse = l.rect_of(Ctl::Collapse).expect("the sidebar button is always shown");
            assert!(bar.iter().all(|(ctl, rect)| *ctl == Ctl::Collapse || rect.x0 >= collapse.x1 - 0.5 || rect.y0 >= line_row.y0), "over {over}: the sidebar button is first in the bar");
        }
        let mut docked = model(Location::Analytics, 3, 3, false);
        docked.side = Some(side(232.0, Float::Docked, 3, 3, Location::Analytics));
        let l = laid(&docked, (800.0, 900.0), &Scroll::default());
        let collapse = l.rect_of(Ctl::Collapse).expect("Hide Sidebar is offered beside a shown sidebar");
        for (at, ctl, _, rect, _) in l.controls() {
            assert!(!in_bar_zone(&l, at) || ctl == Ctl::Collapse || apart(collapse, rect), "{ctl:?} {rect:?} covers the sidebar button {collapse:?}");
        }
    }

    #[test]
    fn the_step_group_lies_between_play_and_the_rate_on_the_capsule_s_centre_line_and_leads_the_timeline_row_when_narrow() {
        let c = chrome();
        for (m, size) in [(model(Location::Analytics, 3, 3, false), (1600.0, 1000.0)), (narrow(Location::Analytics, false), (800.0, 900.0))] {
            let l = laid(&m, size, &Scroll::default());
            let (play, steps, speed) = (l.rect_of(Ctl::Play).expect("play"), l.rect_of(Ctl::Steps).expect("the step group"), l.rect_of(Ctl::Speed).expect("the rate"));
            assert_eq!((steps.width(), steps.height()), (c.speed_step_column * f32::from(crate::frame::STEPS) + c.speed_group_pad_x * 2.0, c.speed_group_height), "{size:?}: the step group is five columns and its padding, 30 tall");
            assert!(play.x1 <= steps.x0 - c.speed_play_gap + 0.5 && steps.x1 <= speed.x0 - c.speed_rate_gap + 0.5, "{size:?}: play, the steps, then the rate: {play:?} {steps:?} {speed:?}");
            for rect in [play, speed] {
                assert!((rect.centre().y - steps.centre().y).abs() < 0.5, "{size:?}: one centre line: {rect:?} {steps:?}");
            }
            let columns: Vec<Rect> = l.items.iter().filter(|p| matches!(p.kind, Kind::Step(_))).map(|p| p.rect).collect();
            assert_eq!(columns.len(), 5);
            assert!(columns.iter().all(|column| column.x0 >= steps.x0 && column.x1 <= steps.x1 && column.width() == c.speed_step_column), "{size:?}: five columns inside the group");
            let in_line = l.items.iter().find(|p| p.kind == Kind::Region(Region::Line)).is_some_and(|row| steps.y0 >= row.rect.y0 && steps.y1 <= row.rect.y1);
            assert_eq!(in_line, size.0 < 1000.0, "{size:?}: the capsule leads the timeline row only below 1,000 px");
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
    fn the_sidebar_over_the_page_lies_on_a_scrim_that_takes_a_click_beside_it() {
        let m = narrow(Location::Analytics, true);
        let l = laid(&m, (800.0, 900.0), &Scroll::default());
        let side = l.side.expect("the sidebar lies over the page");
        assert_eq!((side.x0, side.width()), (0.0, 232.0));
        assert_eq!(l.bar.x0, 0.0, "the page keeps the whole width under it");
        assert!(l.scrim.is_some() && rail(&l, 4.0).is_none(), "a scrim lies under it and there is no resize rail");
        assert_eq!(l.hit(600.0, 500.0), Some(Ctl::Scrim), "a click beside the sidebar lands on the scrim");
        let settings = l.rect_of(Ctl::Settings).expect("settings").centre();
        assert_eq!(l.hit(settings.x, settings.y), Some(Ctl::Settings), "the sidebar's own rows sit above the scrim");
        let mut sliding = m;
        if let Some(side) = sliding.side.as_mut() {
            side.shown = 0.5;
        }
        let half = laid(&sliding, (800.0, 900.0), &Scroll::default());
        assert_eq!(half.side.map(|side| side.x0), Some(-116.0), "half way in, it has slid half its width");
        assert_eq!(half.scrim.map(|(_, shown)| shown), Some(0.5), "and the scrim is half faded in");
    }

    #[test]
    fn zoom_lies_at_the_end_of_the_timeline_row_at_every_width_and_never_in_the_bar() {
        for (width, narrow_bar) in [(700.0, true), (800.0, true), (1000.0, false), (1600.0, false), (2400.0, false)] {
            let m = if narrow_bar { narrow(Location::Analytics, false) } else { model(Location::Analytics, 3, 3, false) };
            let l = laid(&m, (width, 900.0), &Scroll::default());
            let line_row = l.items.iter().find(|p| p.kind == Kind::Region(Region::Line)).expect("a timeline row").rect;
            let track = l.line.expect("a track");
            let span = l.items.iter().find(|p| p.kind == Kind::Span).expect("the zoom span").rect;
            let (out, zoom_in) = (l.rect_of(Ctl::ZoomOut).expect("zoom out"), l.rect_of(Ctl::ZoomIn).expect("zoom in"));
            for rect in [out, span, zoom_in] {
                assert!(rect.y0 >= line_row.y0 - 0.5 && rect.y1 <= line_row.y1 + 0.5, "{width}: zoom lies in the timeline row: {rect:?}");
                assert!(rect.x0 >= track.x1 - 0.5, "{width}: after the track: {rect:?} {track:?}");
            }
            assert!(zoom_in.y1 <= span.y0 + 0.5 && span.y1 <= out.y0 + 0.5, "{width}: zoom controls share one column with the span between them");
        }
    }

    #[test]
    fn opening_a_campaign_keeps_the_sidebar_and_timeline_in_place() {
        for width in [800.0, 1280.0] {
            let mut m = model(Location::Map, 7, 4, false);
            let layout = |m: &Model| laid(m, (width, 800.0), &Scroll::default());
            let opened = layout(&m);
            m.timeline = None;
            let empty = layout(&m);
            assert_eq!(empty.main, opened.main);
            assert_eq!(empty.rect_of(Ctl::Map), opened.rect_of(Ctl::Map));
            assert_eq!(empty.rect_of(Ctl::Page(0)), opened.rect_of(Ctl::Page(0)));
            assert_eq!(empty.line, opened.line);
        }
    }

    #[test]
    fn the_campaign_head_lays_a_rectangular_flag_and_the_whole_name_on_two_lines() {
        let mut m = model(Location::Analytics, 3, 3, false);
        if let Some(side) = m.side.as_mut() {
            side.width = f32::from(app_state::settings::Settings::default().sidebar.width);
        }
        let l = laid(&m, (1600.0, 1000.0), &Scroll::default());
        let c = chrome();
        let head = l.items.iter().position(|p| matches!(p.kind, Kind::Control(Ctl::Campaign, _))).expect("the campaign head");
        let flag = l.items.iter().find(|p| matches!(p.kind, Kind::Art { .. }) && p.owner == Some(head)).expect("its flag").rect;
        assert_eq!((flag.width(), flag.height()), (c.side_campaign_flag_width, c.side_campaign_flag_height), "the shared rectangular flag");
        let lines: Vec<&str> = l.items.iter().filter_map(|p| match &p.kind {
            Kind::Text { text, role, .. } if p.owner == Some(head) && *role == c.side_campaign_font => Some(text.as_str()),
            _ => None,
        }).collect();
        assert_eq!(lines, ["SPR 1936–1943", "(Multiplayer)"], "the whole name wraps onto two lines");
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
        let rails: Vec<Rect> = l.items.iter().filter(|placed| matches!(placed.kind, Kind::Rail { .. })).map(|placed| placed.rect).collect();
        assert_eq!(rails, [pages, library], "each cut list shows the shared rail beside it");
        let ten = model(Location::Analytics, 10, 3, false);
        let zoomed = laid(&ten, (1024.0 / 1.75, 640.0 / 1.75), &Scroll::default());
        let (pages, content) = zoomed.pages.expect("a pages region at 175 % in a 1024 by 640 window");
        assert!(pages.height() >= content - 0.5 || zoomed.items.iter().any(|placed| matches!(placed.kind, Kind::Rail { .. }) && placed.rect == pages), "pages that do not all fit show a rail: {pages:?} of {content}");
        let short = laid(&m, (640.0, 400.0), &Scroll::default());
        let settings = short.rect_of(Ctl::Settings).expect("settings");
        assert!(settings.y1 <= 400.0, "a window too short for the lists' kept rows still shows Settings: {settings:?}");
        let update = short.slot(Slot::Update).expect("the sidebar keeps the update button beside Settings");
        assert!(settings.x1 <= update.x0 && (settings.centre().y - update.centre().y).abs() < 0.5, "{settings:?} {update:?}");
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
        let archive = l.rect_of(Ctl::Archive).expect("the archive control");
        assert!(pages.y1 <= archive.y0 - 0.5, "the page list stops above the archive: {pages:?} {archive:?}");
        let settings = l.rect_of(Ctl::Settings).expect("settings");
        for at in 0..3 {
            let line = l.rect_of(Ctl::Line(at)).expect("every library line is shown");
            assert!(line.y0 >= library.y0 - 0.5 && line.y1 <= library.y1 + 0.5 && line.y1 <= settings.y0 + 0.5, "library line {at} sits in its region above Settings: {line:?} {library:?} {settings:?}");
        }
    }

    #[test]
    fn page_rows_are_compact_with_a_plain_count_and_the_current_page_takes_the_tint() {
        let c = chrome();
        let mut m = model(Location::Analytics, 5, 3, false);
        let l = laid(&m, (1600.0, 1000.0), &Scroll::default());
        let row = l.rect_of(Ctl::Page(1)).expect("a page row");
        assert_eq!(row.height(), c.nav_child_height);
        let owner = l.items.iter().position(|p| matches!(p.kind, Kind::Control(Ctl::Page(1), _))).expect("the row");
        assert!(l.items.iter().any(|p| p.owner == Some(owner) && matches!(&p.kind, Kind::Text { text, role, .. } if text == "1" && *role == c.side_tally_font)), "the count is plain text");
        assert!(matches!(l.find(Ctl::Page(0)).map(|p| &p.kind), Some(Kind::Control(_, skin)) if skin.tint), "the current page carries the tint");
        if let Some(side) = m.side.as_mut() {
            side.tint_at = Some(1.5);
        }
        let sliding = laid(&m, (1600.0, 1000.0), &Scroll::default());
        let (tint, _) = sliding.tint.expect("a sliding tint");
        let (first, second) = (sliding.rect_of(Ctl::Page(1)).expect("row"), sliding.rect_of(Ctl::Page(2)).expect("row"));
        assert!(tint.y0 > first.y0 && tint.y0 < second.y0, "the tint slides between rows: {tint:?}");
        assert!(matches!(sliding.find(Ctl::Page(0)).map(|p| &p.kind), Some(Kind::Control(_, skin)) if !skin.tint), "while it slides no row draws its own");
    }

    #[test]
    fn map_tools_sit_in_the_bar_and_fold_into_more_only_when_the_bar_runs_out_of_room() {
        let m = model(Location::Map, 3, 3, false);
        let all = m.bar.tools.as_ref().expect("map tools").list();
        assert_eq!(all, [Tool::Settings, Tool::PopOut, Tool::FullScreen, Tool::Camera(0), Tool::Camera(1), Tool::Camera(2), Tool::Overlays, Tool::Export, Tool::Mute], "Map Settings, Pop Out Map, Full Screen, then the camera, then Export Map and Mute");
        let wide = laid(&m, (2400.0, 900.0), &Scroll::default());
        assert!(wide.folded.is_empty() && wide.find(Ctl::More).is_none(), "a wide bar shows every tool");
        let rects: Vec<Rect> = all.iter().map(|tool| wide.rect_of(Ctl::Tool(*tool)).expect("each tool is in the bar")).collect();
        assert!(rects.windows(2).all(|pair| pair[0].x1 <= pair[1].x0), "tools run left to right in their order");
        let minimise = wide.rect_of(Ctl::Minimise).expect("window buttons");
        assert!(rects.iter().all(|rect| rect.x1 <= minimise.x0 && rect.y1 <= wide.line.expect("timeline").y0), "every tool sits in the bar row before the window buttons, never on the map");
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
    fn at_every_font_size_the_sidebar_holds_find_a_campaign_whole_and_a_cramped_one_says_find() {
        let c = chrome();
        let size_range = app_state::settings::TEXT_SIZE;
        for size in (size_range.start().round() as u8)..=(size_range.end().round() as u8) {
            let factor = f32::from(size) / f32::from(app_state::settings::Typography::default().size);
            let typography = scene_style::Typography { interface: factor, display: factor, diagnostics: factor, ..scene_style::Typography::default() };
            let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE).typed(typography);
            let width_of = |text: &str| Mono.width(text, &tokens.type_scale.get(c.nav_font));
            let keycap = c.keycap_menu_min_width + tokens.space.xs;
            let mut m = model(Location::Analytics, 3, 3, false);
            m.side.as_mut().expect("a sidebar").archive = true;
            let setting = app_state::settings::Settings::default().sidebar.width;
            m.side.as_mut().expect("a sidebar").width = crate::chrome::sidebar_width(setting, None, factor, 1920.0 - c.min_content_width);
            let l = lay_out(&m, (1920.0, 1080.0), &tokens, &c, &Mono, &Scroll::default(), true);
            let field = l.slot(Slot::Search).expect("the search field").width() - keycap;
            assert!(field >= width_of(crate::chrome::SEARCH), "{size} px: the field holds {} px of the {} px Find A Campaign needs", field, width_of(crate::chrome::SEARCH));
            assert_eq!(crate::chrome::search_hint(field, width_of), crate::chrome::SEARCH, "{size} px");
            let cramped = width_of(crate::chrome::SEARCH) - 1.0;
            assert_eq!(crate::chrome::search_hint(cramped, width_of), crate::chrome::SEARCH_SHORT, "{size} px: a field too narrow for the whole placeholder says Find, never a cut word");
            assert!(crate::chrome::sidebar_width(setting, None, factor, 150.0) <= 150.0, "the sidebar never takes more than the window's room");
        }
    }

    #[test]
    fn the_bar_s_actions_say_their_words_together_when_they_all_fit_and_fold_to_icons_together_when_not() {
        let worded = |l: &Laid, ctls: &[Ctl]| ctls.iter().map(|ctl| label_of(l, *ctl).map(|(text, _)| text)).collect::<Vec<_>>();
        let page = [Ctl::Edit, Ctl::ExportPage];
        let wide = laid(&model(Location::Analytics, 3, 3, false), (1920.0, 1080.0), &Scroll::default());
        assert_eq!(worded(&wide, &page), [Some(crate::arrange::EDIT.to_owned()), Some(super::super::input::EXPORT_PAGE.to_owned())], "at 1920 px Edit Layout and Export Page say their words");
        let edit = wide.rect_of(Ctl::Edit).expect("edit");
        let (_, word) = label_of(&wide, Ctl::Edit).expect("a word");
        assert!(word.x0 >= edit.x0 && word.x1 <= edit.x1, "the word lies inside its control, so it takes the click: {word:?} {edit:?}");
        let map = model(Location::Map, 3, 3, false);
        let tools: Vec<Ctl> = map.bar.tools.as_ref().expect("map tools").list().into_iter().map(Ctl::Tool).collect();
        let roomy = laid(&map, (3200.0, 1080.0), &Scroll::default());
        assert!(worded(&roomy, &tools).iter().all(Option::is_some), "with room the map's tools say their words too");
        for (model, ctls) in [(model(Location::Analytics, 3, 3, false), page.to_vec()), (map, tools)] {
            for width in (700..=3200).step_by(40) {
                let l = laid(&model, (width as f32, 1080.0), &Scroll::default());
                let shown: Vec<Ctl> = ctls.iter().copied().filter(|ctl| l.find(*ctl).is_some()).collect();
                let words = worded(&l, &shown);
                assert!(words.iter().all(Option::is_some) || words.iter().all(Option::is_none), "{width}: the set is worded together or not at all: {words:?}");
                assert!(words.iter().all(Option::is_none) || (l.folded.is_empty() && l.find(Ctl::More).is_none()), "{width}: words are dropped before any tool folds into More");
                if words.iter().all(Option::is_some) {
                    let mut bare = model.clone();
                    (bare.bar.page_actions, bare.bar.tools) = (crate::frame::PageActions::None, None);
                    let alone = laid(&bare, (width as f32, 1080.0), &Scroll::default());
                    assert_eq!(l.rect_of(Ctl::Play), alone.rect_of(Ctl::Play), "{width}: words never move play from where it lies with no actions beside it");
                }
                if let (Some(first), Some(speed)) = (shown.first().and_then(|ctl| l.rect_of(*ctl)), l.rect_of(Ctl::Speed)) {
                    assert!(first.x0 >= speed.x1, "{width}: the actions never slide under play and speed");
                }
            }
        }
        let narrow = laid(&model(Location::Analytics, 3, 3, false), (800.0, 900.0), &Scroll::default());
        assert_eq!(worded(&narrow, &page), [None, None], "at 800 px both are icons");
    }

    #[test]
    fn a_game_window_that_does_not_fit_the_page_is_named_on_full_screen_as_the_widget_names_it() {
        let mut m = model(Location::Map, 3, 3, false);
        let note = crate::map::cut_note("Example Window");
        m.bar.tools.as_mut().expect("map tools").pane_cut = Some(note.clone());
        assert_eq!(note, "Example Window doesn’t fit here");
        let wide = laid(&m, (2400.0, 900.0), &Scroll::default());
        assert_eq!(super::super::cue(&m, &wide, Ctl::Tool(Tool::FullScreen)), Some(note.as_str()), "Full Screen names the window that does not fit");
        assert_eq!(super::super::cue(&m, &wide, Ctl::Tool(Tool::Export)), None, "no other tool is cued");
        let narrow = laid(&m, (800.0, 700.0), &Scroll::default());
        assert!(narrow.folded.contains(&Tool::FullScreen));
        assert_eq!(super::super::cue(&m, &narrow, Ctl::More), Some(note.as_str()), "folded, More names it");
        m.bar.tools.as_mut().expect("map tools").pane_cut = Some(crate::map::cut_note(""));
        assert_eq!(super::super::cue(&m, &wide, Ctl::Tool(Tool::FullScreen)), Some("The open game window doesn’t fit here"), "a window with no name is the open game window");
    }

    #[test]
    fn the_aircraft_chip_sits_with_the_map_tools_and_folds_into_more_after_them() {
        let mut m = model(Location::Map, 3, 3, false);
        m.bar.aircraft = Some(crate::frame::AircraftChip { title: "Free Camera".into(), spoken: "Aircraft: none, free camera".into(), tip: String::new(), open: false, dot: None });
        let all = m.bar.tools.as_ref().expect("map tools").list();
        let wide = laid(&m, (2400.0, 900.0), &Scroll::default());
        let chip = wide.rect_of(Ctl::Aircraft).expect("the chip is in the bar");
        let last = wide.rect_of(Ctl::Tool(all[all.len() - 1])).expect("the last tool");
        assert!(last.x1 <= chip.x0 && chip.x1 <= wide.rect_of(Ctl::Minimise).expect("window buttons").x0, "the chip follows the map tools: {last:?} {chip:?}");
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
    fn an_export_running_behind_shows_its_ring_chip_in_the_right_group_away_from_play() {
        let mut m = model(Location::Analytics, 3, 3, false);
        m.bar.exporting = Some(crate::frame::ExportChip { title: "Exporting 23%".into(), spoken: "Exporting 23%".into(), progress: Some(0.23) });
        let l = laid(&m, (1600.0, 900.0), &Scroll::default());
        let chip = l.rect_of(Ctl::Exporting).expect("the chip is in the bar");
        let speed = l.rect_of(Ctl::Speed).expect("speed");
        let export = l.rect_of(Ctl::ExportPage).expect("export");
        assert!(chip.x0 > speed.x1 && chip.x0 >= export.x1, "the chip sits at the right end of the bar, never beside play: {chip:?} {speed:?}");
        assert!(l.items.iter().any(|p| p.kind == Kind::Ring(0.23)), "with a progress ring");
    }

    #[test]
    fn a_page_note_says_a_read_in_the_bar_without_moving_the_page_or_taking_a_tab_stop() {
        let mut m = model(Location::Analytics, 3, 3, false);
        for width in [1600.0, 900.0] {
            let quiet = laid(&m, (width, 900.0), &Scroll::default());
            m.bar.note = Some(crate::frame::PageNote { title: "Reading · 1 Jan 1941".into(), value: Some("2 of 9 datasets read".into()), progress: Some(2.0 / 9.0) });
            let l = laid(&m, (width, 900.0), &Scroll::default());
            let note = l.items.iter().find(|p| p.kind == Kind::Region(Region::Note)).expect("the note is in the bar").rect;
            assert!(note.y0 >= l.bar.y0 && note.y1 <= l.bar.y1, "{width}: the note sits in the bar: {note:?} {:?}", l.bar);
            assert_eq!(l.main, quiet.main, "{width}: the page under the bar does not move for the note");
            assert_eq!(l.controls().count(), quiet.controls().count(), "{width}: the note is not a control");
            assert!(l.items.iter().any(|p| p.kind == Kind::Ring(2.0 / 9.0)), "{width}: datasets read of datasets asked, as a ring");
            m.bar.note = Some(crate::frame::PageNote { title: "Reading · 1 Jan 1941".into(), value: None, progress: None });
            let unmeasured = laid(&m, (width, 900.0), &Scroll::default());
            assert!(!unmeasured.items.iter().any(|p| matches!(p.kind, Kind::Ring(_))), "{width}: a note with no measure draws no made-up ring");
            m.bar.note = None;
        }
    }

    #[test]
    fn a_tight_edit_bar_keeps_whole_picker_labels_or_icons_and_room_around_playback() {
        let c = chrome();
        let mut m = model(Location::Analytics, 3, 3, false);
        m.side.as_mut().expect("docked").width = 232.0;
        m.bar.country.as_mut().expect("country").flag = Some(Art::missing("SPR", "a test flag"));
        m.bar.page_actions = crate::frame::PageActions::Arranging { reset: false, dirty: false };
        let (tokens, _) = styles();
        for width in [1024.0, 1100.0, 1200.0, 1600.0] {
            let l = laid(&m, (width, 680.0), &Scroll::default());
            for ctl in [Ctl::Country, Ctl::History] {
                if let Some((text, rect)) = label_of(&l, ctl) {
                    let full = Mono.width(&text, &tokens.type_scale.get(c.bar_chip_font));
                    assert!(rect.width() >= full - 0.5, "{width}: {ctl:?} gets {rect:?} for a {full} pt label");
                } else {
                    let owner = l.find(ctl).expect("the picker remains available").owner;
                    let mut children = l.items.iter().filter(|p| p.owner == owner);
                    assert!(children.any(|p| matches!(p.kind, Kind::Art { .. } | Kind::Icon { icon: Icon::History, .. })));
                    assert!(children.any(|p| matches!(p.kind, Kind::Icon { icon: Icon::ChevronDown, .. })));
                }
            }
            let joined = l.items.iter().find(|p| p.kind == Kind::Joined).expect("playback").rect;
            let history = l.rect_of(Ctl::History).expect("history");
            let add = l.rect_of(Ctl::AddWidget).expect("add");
            if joined.y0 < history.y1 {
                assert!(history.x1 + c.bar_left_gap <= joined.x0 && joined.x1 + c.bar_left_gap <= add.x0, "{width}: {history:?} {joined:?} {add:?}");
            }
        }
    }

    #[test]
    fn editing_shows_add_reset_discard_and_done_with_its_menu_and_keeps_the_timeline_and_zoom() {
        let mut m = model(Location::Analytics, 3, 3, false);
        m.bar.page_actions = crate::frame::PageActions::Arranging { reset: false, dirty: true };
        let reset = laid(&m, (1600.0, 900.0), &Scroll::default());
        assert!(reset.find(Ctl::ResetLayout).is_none(), "a draft at its defaults omits Reset even if it has unsaved changes");
        m.bar.page_actions = crate::frame::PageActions::Arranging { reset: true, dirty: true };
        let l = laid(&m, (1600.0, 900.0), &Scroll::default());
        let order: Vec<Rect> = [Ctl::AddWidget, Ctl::ResetLayout, Ctl::Discard, Ctl::Done, Ctl::DoneMenu].iter().map(|ctl| l.rect_of(*ctl).unwrap_or_else(|| panic!("{ctl:?} is shown while editing"))).collect();
        assert!(order.windows(2).all(|pair| pair[0].x1 <= pair[1].x0 + 0.5), "add, reset, discard, done and its menu run left to right");
        for gone in [Ctl::Edit, Ctl::ExportPage] {
            assert!(l.find(gone).is_none(), "{gone:?} gives way while editing");
        }
        assert!(l.find(Ctl::ZoomIn).is_some() && l.line.is_some(), "the timeline and its zoom stay, dimmed");
        let done = l.rect_of(Ctl::Done).expect("done");
        assert!(l.items.iter().any(|p| p.kind == Kind::Dot(crate::frame::Dot::Unsaved) && p.rect.x0 >= done.x0 && p.rect.x1 <= done.x1), "an unsaved draft puts its dot inside Done");
        let centre = l.rect_of(Ctl::DoneMenu).expect("menu").centre();
        assert_eq!(l.hit(centre.x, centre.y), Some(Ctl::DoneMenu), "the menu half of Done is its own target");
        assert!(l.leaving.is_empty(), "nothing fades out once the switch has settled");
        m.bar.actions_was = Some(crate::frame::PageActions::View);
        let crossing = laid(&m, (1600.0, 900.0), &Scroll::default());
        assert_eq!(crossing.items, l.items, "the outgoing set never moves the incoming one");
        let view = laid(&Model { bar: Bar { page_actions: crate::frame::PageActions::View, actions_was: None, ..m.bar.clone() }, ..m }, (1600.0, 900.0), &Scroll::default());
        let at = |items: &[Placed], ctl: Ctl| items.iter().find(|p| matches!(p.kind, Kind::Control(at, _) if at == ctl)).map(|p| p.rect);
        for ctl in [Ctl::Edit, Ctl::ExportPage] {
            assert_eq!(at(&crossing.leaving, ctl), view.rect_of(ctl), "{ctl:?} fades out where it stood before editing");
            assert!(crossing.find(ctl).is_none(), "and can't be hit, focused or named while it goes");
        }
        let right = |items: &[Placed]| items.iter().find(|p| p.kind == Kind::Region(Region::Actions)).map(|p| p.rect.x1);
        assert_eq!(right(&crossing.leaving), right(&crossing.items), "both sets end at the same right edge, so they overlap");
    }
}

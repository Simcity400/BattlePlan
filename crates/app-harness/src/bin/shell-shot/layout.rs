use crate::art::Flag;
use crate::icons::Ico;
use scene_marks::{Rect, TextMeasure};
use scene_style::{TypeFamily, TypeStyle};
use scene_text::TextSystem;
use taffy::prelude::*;

pub const LINE: f32 = 1.35;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Ctl {
    Campaign,
    Map,
    Analytics,
    Page(usize),
    AddFolder,
    Lib(usize),
    Archive,
    Settings,
    SidebarToggle,
    Country,
    Play,
    Speed,
    ZoomOut,
    Zoom,
    ZoomIn,
    Timeline,
    Minimise,
    Maximise,
    Close,
}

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
    Fill2,
    Close,
    Lift { raise: bool, shadow: bool },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Skin {
    pub glass: Option<(Face, bool)>,
    pub hover: Hover,
    pub press: bool,
    pub radius: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InkRole {
    Text,
    Text2,
    Text3,
    TintInk,
    Sep,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Font {
    pub size: f32,
    pub weight: u16,
    pub tracking: f32,
    pub tabular: bool,
}

impl Font {
    pub const fn new(size: f32, weight: u16) -> Self {
        Font { size, weight, tracking: 0.0, tabular: false }
    }

    pub const fn tracked(self, em: f32) -> Self {
        Font { tracking: em, ..self }
    }

    pub const fn tabular(self) -> Self {
        Font { tabular: true, ..self }
    }

    pub fn style(&self, s: f32) -> TypeStyle {
        let size = self.size * s;
        TypeStyle { size, line_height: size * LINE, weight: self.weight, tracking: self.tracking * size, tabular: self.tabular, family: TypeFamily::Interface }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Box,
    Text { text: String, font: Font, ink: InkRole, centred: bool },
    Icon { ico: Ico, stroke: f32, ink: InkRole, rotate: f32, nudge: f32 },
    Flag(Flag),
    Medal(Flag),
    Rule(InkRole),
    Pill,
    Control(Ctl, Skin),
    Brand,
    Joined,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Zone {
    Side,
    Bar,
    Caption,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Plane {
    Chrome,
    Glass,
    Top,
}

pub struct El {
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

#[derive(Clone, Debug)]
pub struct Placed {
    pub kind: Kind,
    pub rect: Rect,
    pub zone: Zone,
    pub plane: Plane,
    pub owner: Option<usize>,
    pub parent: Option<usize>,
}

pub struct Laid {
    pub items: Vec<Placed>,
    pub size: (f32, f32),
    pub nodes: usize,
}

impl Laid {
    pub fn find(&self, ctl: Ctl) -> Option<(usize, &Placed)> {
        self.items.iter().enumerate().find(|(_, p)| matches!(p.kind, Kind::Control(c, _) if c == ctl))
    }

    pub fn rect_of(&self, ctl: Ctl) -> Rect {
        self.find(ctl).map_or(Rect::new(0.0, 0.0, 0.0, 0.0), |(_, p)| p.rect)
    }

    pub fn controls(&self) -> impl DoubleEndedIterator<Item = (usize, Ctl, Skin, Rect)> + '_ {
        self.items.iter().enumerate().filter_map(|(i, p)| match p.kind {
            Kind::Control(c, s) => Some((i, c, s, p.rect)),
            _ => None,
        })
    }

    pub fn pane(&self) -> Rect {
        self.items.iter().find(|p| matches!(p.kind, Kind::Box) && p.zone == Zone::Bar && p.parent == Some(0)).map_or(Rect::new(0.0, 0.0, 0.0, 0.0), |p| p.rect)
    }

    pub fn bar(&self) -> Rect {
        self.items.iter().find(|p| p.zone == Zone::Bar && matches!(p.kind, Kind::Box) && p.parent.is_some_and(|q| self.items[q].parent == Some(0))).map_or(Rect::new(0.0, 0.0, 0.0, 0.0), |p| p.rect)
    }
}

fn px(v: f32) -> LengthPercentage {
    length(v)
}

fn sq(w: f32, h: f32) -> Size<Dimension> {
    Size { width: length(w), height: length(h) }
}

fn pad(l: f32, r: f32, t: f32, b: f32) -> taffy::Rect<LengthPercentage> {
    taffy::Rect { left: px(l), right: px(r), top: px(t), bottom: px(b) }
}

fn margin(l: LengthPercentageAuto, r: LengthPercentageAuto, t: f32, b: f32) -> taffy::Rect<LengthPercentageAuto> {
    taffy::Rect { left: l, right: r, top: length(t), bottom: length(b) }
}

fn row(gap: f32) -> Style {
    Style { display: Display::Flex, flex_direction: FlexDirection::Row, align_items: AlignItems::CENTER, gap: Size { width: px(gap), height: px(0.0) }, ..Default::default() }
}

fn column(gap: f32) -> Style {
    Style { display: Display::Flex, flex_direction: FlexDirection::Column, gap: Size { width: px(0.0), height: px(gap) }, ..Default::default() }
}

fn centred(w: f32, h: f32) -> Style {
    Style { display: Display::Flex, align_items: AlignItems::CENTER, justify_content: JustifyContent::CENTER, size: sq(w, h), flex_shrink: 0.0, ..Default::default() }
}

struct Builder<'a> {
    text: &'a TextSystem,
    s: f32,
}

impl Builder<'_> {
    fn text(&self, t: &str, font: Font, ink: InkRole) -> El {
        let w = self.text.width(t, &font.style(self.s)) / self.s;
        el(Style { size: sq(w.ceil(), font.size * LINE), flex_shrink: 0.0, ..Default::default() }, Kind::Text { text: t.to_owned(), font, ink, centred: false }, vec![])
    }

    fn text_min(&self, t: &str, font: Font, ink: InkRole, min: f32) -> El {
        let w = (self.text.width(t, &font.style(self.s)) / self.s).ceil().max(min);
        el(Style { size: sq(w, font.size * LINE), flex_shrink: 0.0, ..Default::default() }, Kind::Text { text: t.to_owned(), font, ink, centred: true }, vec![])
    }

    fn icon(&self, ico: Ico, size: f32, stroke: f32, ink: InkRole) -> El {
        el(Style { size: sq(size, size), flex_shrink: 0.0, ..Default::default() }, Kind::Icon { ico, stroke, ink, rotate: 0.0, nudge: 0.0 }, vec![])
    }

    fn chev(&self, rotate: f32) -> El {
        el(Style { size: sq(12.0, 12.0), flex_shrink: 0.0, ..Default::default() }, Kind::Icon { ico: Ico::Chev, stroke: 2.2, ink: InkRole::Text3, rotate, nudge: 0.0 }, vec![])
    }

    fn pill(&self, count: &str, ink: InkRole) -> El {
        let t = self.text(count, Font::new(11.5, 600).tabular(), ink);
        let style = Style {
            display: Display::Flex,
            align_items: AlignItems::CENTER,
            justify_content: JustifyContent::CENTER,
            min_size: Size { width: length(22.0), height: auto() },
            size: Size { width: auto(), height: length(20.0) },
            padding: pad(7.0, 7.0, 0.0, 0.0),
            margin: margin(auto(), length(0.0), 0.0, 0.0),
            flex_shrink: 0.0,
            ..Default::default()
        };
        el(style, Kind::Pill, vec![t])
    }

    fn nav(&self, ctl: Ctl, ico: Ico, label: &str, current: bool, child: bool, extra: Vec<El>) -> El {
        let (h, icon, font) = if child { (32.0, 16.0, 13.5) } else { (36.0, 18.0, 14.0) };
        let ink = if current { InkRole::TintInk } else { InkRole::Text2 };
        let mut kids = vec![self.icon(ico, icon, 1.6, ink), self.text(label, Font::new(font, if current { 600 } else { 500 }), if current { InkRole::TintInk } else { InkRole::Text })];
        kids.extend(extra);
        let skin = if current {
            Skin { glass: Some((Face::Tint, true)), hover: Hover::None, press: false, radius: 13.0 }
        } else {
            Skin { glass: None, hover: Hover::Glow, press: false, radius: 13.0 }
        };
        el(Style { size: Size { width: auto(), height: length(h) }, padding: pad(11.0, 8.0, 0.0, 0.0), flex_shrink: 0.0, ..row(12.0) }, Kind::Control(ctl, skin), kids)
    }

    fn lib(&self, ctl: Ctl, lead: El, label: &str, current: bool, extra: Vec<El>) -> El {
        let mut kids = vec![lead, self.text(label, Font::new(13.5, if current { 600 } else { 500 }), InkRole::Text)];
        kids.extend(extra);
        let skin = if current {
            Skin { glass: Some((Face::Strong, true)), hover: Hover::None, press: false, radius: 12.0 }
        } else {
            Skin { glass: None, hover: Hover::Glow, press: false, radius: 12.0 }
        };
        el(Style { size: Size { width: auto(), height: length(34.0) }, padding: pad(10.0, 8.0, 0.0, 0.0), flex_shrink: 0.0, ..row(11.0) }, Kind::Control(ctl, skin), kids)
    }

    fn flag(&self, f: Flag) -> El {
        el(Style { size: sq(22.0, 15.0), flex_shrink: 0.0, ..Default::default() }, Kind::Flag(f), vec![])
    }

    fn ghost(&self, ctl: Ctl, size: f32, round: bool, ico: Ico, icon: f32) -> El {
        let skin = Skin { glass: None, hover: Hover::Fill, press: false, radius: if round { size * 0.5 } else { 10.0 } };
        el(centred(size, size), Kind::Control(ctl, skin), vec![self.icon(ico, icon, 1.7, InkRole::Text2)])
    }

    fn sidebar(&self, pages: &[(Ico, &str, &str)], library: &[(Flag, &str)]) -> El {
        let brand = el(
            Style { size: Size { width: auto(), height: length(30.0) }, padding: pad(4.0, 0.0, 0.0, 0.0), flex_shrink: 0.0, ..row(11.0) },
            Kind::Box,
            vec![el(centred(30.0, 30.0), Kind::Brand, vec![self.icon(Ico::Mark, 16.0, 0.0, InkRole::TintInk)]), self.text("BattlePlan", Font::new(15.5, 650).tracked(-0.025), InkRole::Text)],
        );
        let title = el(row(5.0), Kind::Box, vec![self.text("Germany 1936", Font::new(15.0, 600).tracked(-0.01), InkRole::Text), self.chev(0.0)]);
        let campaign = el(
            Style { margin: margin(length(0.0), length(0.0), 24.0, 16.0), flex_shrink: 0.0, ..row(12.0) },
            Kind::Control(Ctl::Campaign, Skin { glass: None, hover: Hover::None, press: false, radius: 0.0 }),
            vec![
                el(Style { size: sq(40.0, 40.0), flex_shrink: 0.0, ..Default::default() }, Kind::Medal(Flag::Ger), vec![]),
                el(column(0.0), Kind::Box, vec![title, self.text("7 mods", Font::new(12.5, 400), InkRole::Text3)]),
            ],
        );
        let rule = el(
            Style { size: Size { width: auto(), height: length(2.0) }, margin: margin(length(-16.0), length(-14.0), 0.0, 12.0), flex_shrink: 0.0, ..Default::default() },
            Kind::Rule(InkRole::Sep),
            vec![],
        );
        let children: Vec<El> = pages
            .iter()
            .enumerate()
            .map(|(i, (ico, label, count))| self.nav(Ctl::Page(i), *ico, label, false, true, vec![self.pill(count, InkRole::Text3)]))
            .collect();
        let group = el(
            column(0.0),
            Kind::Box,
            vec![
                self.nav(Ctl::Analytics, Ico::Grid, "Analytics", false, false, vec![el(Style { margin: margin(auto(), length(0.0), 0.0, 0.0), ..Default::default() }, Kind::Box, vec![self.chev(0.0)])]),
                el(Style { padding: pad(20.0, 0.0, 2.0, 4.0), ..column(2.0) }, Kind::Box, children),
            ],
        );
        let nav = el(
            column(2.0),
            Kind::Box,
            vec![
                self.nav(Ctl::Map, Ico::Map, "Campaign map", true, false, vec![]),
                el(Style { size: Size { width: auto(), height: length(1.0) }, margin: margin(length(10.0), length(10.0), 8.0, 8.0), flex_shrink: 0.0, ..Default::default() }, Kind::Rule(InkRole::Sep), vec![]),
                group,
            ],
        );
        let add = el(centred(24.0, 24.0), Kind::Control(Ctl::AddFolder, Skin { glass: Some((Face::Plain, true)), hover: Hover::Lift { raise: true, shadow: true }, press: true, radius: 12.0 }), vec![self.icon(Ico::Plus, 13.0, 1.8, InkRole::Text3)]);
        let head = el(
            Style { justify_content: JustifyContent::SPACE_BETWEEN, size: Size { width: auto(), height: length(28.0) }, padding: pad(2.0, 2.0, 0.0, 4.0), flex_shrink: 0.0, ..row(0.0) },
            Kind::Box,
            vec![self.text("Library", Font::new(12.0, 500), InkRole::Text3), add],
        );
        let mut lib = vec![head];
        lib.extend(library.iter().enumerate().map(|(i, (f, name))| self.lib(Ctl::Lib(i), self.flag(*f), name, i == 0, vec![])));
        let archive_icon = el(Style { size: sq(17.0, 17.0), margin: margin(length(3.0), length(2.0), 0.0, 0.0), flex_shrink: 0.0, ..Default::default() }, Kind::Icon { ico: Ico::Archive, stroke: 1.7, ink: InkRole::Text2, rotate: 0.0, nudge: 0.0 }, vec![]);
        let chev = el(Style { margin: margin(length(4.0), length(0.0), 0.0, 0.0), ..Default::default() }, Kind::Box, vec![self.chev(-std::f32::consts::FRAC_PI_2)]);
        lib.push(self.lib(Ctl::Archive, archive_icon, "Archive", false, vec![self.pill("3", InkRole::Text3), chev]));
        let library = el(Style { margin: margin(length(0.0), length(0.0), 0.0, 0.0), padding: pad(0.0, 0.0, 12.0, 0.0), flex_grow: 0.0, ..column(2.0) }, Kind::Box, lib);
        let spacer = el(Style { flex_grow: 1.0, ..Default::default() }, Kind::Box, vec![]);
        let foot = el(Style { padding: pad(0.0, 0.0, 8.0, 0.0), ..column(0.0) }, Kind::Box, vec![self.nav(Ctl::Settings, Ico::Sliders, "Settings", false, false, vec![])]);
        zoned(
            el(
                Style { size: Size { width: length(268.0), height: percent(1.0) }, padding: pad(16.0, 14.0, 13.0, 12.0), flex_shrink: 0.0, ..column(0.0) },
                Kind::Box,
                vec![brand, campaign, rule, nav, spacer, library, foot],
            ),
            Zone::Side,
        )
    }

    fn bar(&self, speed: &str, zoom: &str) -> El {
        let toggle = self.ghost(Ctl::SidebarToggle, 32.0, false, Ico::Sidebar, 17.0);
        let chip = el(
            Style { size: Size { width: auto(), height: length(34.0) }, padding: pad(9.0, 11.0, 0.0, 0.0), flex_shrink: 0.0, ..row(8.0) },
            Kind::Control(Ctl::Country, Skin { glass: Some((Face::Plain, true)), hover: Hover::Lift { raise: true, shadow: false }, press: true, radius: 17.0 }),
            vec![self.flag(Flag::Ger), self.text("Germany", Font::new(13.0, 600), InkRole::Text), self.chev(0.0)],
        );
        let left = el(Style { flex_grow: 1.0, flex_shrink: 1.0, flex_basis: length(0.0), min_size: Size { width: length(0.0), height: auto() }, ..row(6.0) }, Kind::Box, vec![toggle, chip]);
        let play = el(
            centred(36.0, 36.0),
            Kind::Control(Ctl::Play, Skin { glass: Some((Face::Tint, true)), hover: Hover::Lift { raise: false, shadow: false }, press: true, radius: 18.0 }),
            vec![el(Style { size: sq(15.0, 15.0), flex_shrink: 0.0, ..Default::default() }, Kind::Icon { ico: Ico::Play, stroke: 0.0, ink: InkRole::TintInk, rotate: 0.0, nudge: 1.0 }, vec![])],
        );
        let sep = el(Style { size: sq(1.0, 18.0), margin: margin(length(6.0), length(1.0), 0.0, 0.0), flex_shrink: 0.0, ..Default::default() }, Kind::Rule(InkRole::Sep), vec![]);
        let speed = el(
            Style { size: Size { width: auto(), height: length(36.0) }, padding: pad(10.0, 9.0, 0.0, 0.0), flex_shrink: 0.0, ..row(3.0) },
            Kind::Control(Ctl::Speed, Skin { glass: None, hover: Hover::Fill, press: false, radius: 18.0 }),
            vec![self.text_min(speed, Font::new(13.0, 600).tabular(), InkRole::Text, 58.0), self.chev(0.0)],
        );
        let joined = el(Style { size: Size { width: auto(), height: length(44.0) }, padding: pad(4.0, 4.0, 4.0, 4.0), flex_shrink: 0.0, ..row(2.0) }, Kind::Joined, vec![play, sep, speed]);
        let slider = el(Style { size: sq(96.0, 24.0), margin: margin(length(4.0), length(4.0), 0.0, 0.0), flex_shrink: 0.0, ..Default::default() }, Kind::Control(Ctl::Zoom, Skin { glass: None, hover: Hover::None, press: false, radius: 0.0 }), vec![]);
        let zoom = el(
            row(4.0),
            Kind::Box,
            vec![
                self.ghost(Ctl::ZoomOut, 28.0, true, Ico::ZoomOut, 15.0),
                slider,
                self.ghost(Ctl::ZoomIn, 28.0, true, Ico::ZoomIn, 15.0),
                el(Style { size: sq((self.text.width(zoom, &Font::new(11.5, 600).tabular().style(self.s)) / self.s).ceil().max(40.0), 11.5 * LINE), ..Default::default() }, Kind::Text { text: zoom.to_owned(), font: Font::new(11.5, 600).tabular(), ink: InkRole::Text3, centred: false }, vec![]),
            ],
        );
        let right = el(
            Style { flex_grow: 1.0, flex_shrink: 1.0, flex_basis: length(0.0), min_size: Size { width: length(0.0), height: auto() }, justify_content: JustifyContent::FLEX_END, padding: pad(0.0, 136.0, 0.0, 0.0), ..row(0.0) },
            Kind::Box,
            vec![zoom],
        );
        let bar_row = el(Style { size: Size { width: auto(), height: length(44.0) }, flex_shrink: 0.0, ..row(0.0) }, Kind::Box, vec![left, joined, right]);
        let tl = el(
            Style { size: Size { width: auto(), height: length(60.0) }, margin: margin(length(0.0), length(0.0), 8.0, 0.0), flex_shrink: 0.0, ..Default::default() },
            Kind::Control(Ctl::Timeline, Skin { glass: None, hover: Hover::None, press: false, radius: 0.0 }),
            vec![],
        );
        let bar = el(Style { padding: pad(10.0, 12.0, 8.0, 6.0), flex_shrink: 0.0, ..column(0.0) }, Kind::Box, vec![bar_row, tl]);
        zoned(el(Style { flex_grow: 1.0, flex_shrink: 1.0, flex_basis: length(0.0), min_size: Size { width: length(0.0), height: auto() }, ..column(0.0) }, Kind::Box, vec![bar]), Zone::Bar)
    }

    fn captions(&self) -> El {
        let button = |ctl: Ctl, ico: Ico, close: bool| {
            el(
                centred(46.0, 32.0),
                Kind::Control(ctl, Skin { glass: None, hover: if close { Hover::Close } else { Hover::Fill2 }, press: false, radius: 0.0 }),
                vec![self.icon(ico, 10.0, 1.0, InkRole::Text2)],
            )
        };
        zoned(
            el(
                Style { position: Position::Absolute, inset: taffy::Rect { left: auto(), right: length(0.0), top: length(0.0), bottom: auto() }, ..row(0.0) },
                Kind::Box,
                vec![button(Ctl::Minimise, Ico::WMin, false), button(Ctl::Maximise, Ico::WMax, false), button(Ctl::Close, Ico::WClose, true)],
            ),
            Zone::Caption,
        )
    }
}

pub const PAGES: [(Ico, &str, &str); 7] = [
    (Ico::Gauge, "Overview", "9"),
    (Ico::Shield, "Army", "12"),
    (Ico::Plane, "Air", "8"),
    (Ico::Anchor, "Navy", "6"),
    (Ico::Factory, "Economy", "10"),
    (Ico::Users, "Diplomacy", "5"),
    (Ico::Eye, "Intelligence", "4"),
];

pub const LIBRARY: [(Flag, &str); 4] = [(Flag::Ger, "Germany 1936"), (Flag::Sov, "Soviet Union 1939"), (Flag::Jap, "Japan 1937"), (Flag::Eng, "United Kingdom 1936")];

struct Flat {
    kind: Kind,
    zone: Zone,
    parent: Option<usize>,
    node: NodeId,
}

fn insert(tree: &mut TaffyTree<()>, e: El, zone: Zone, parent: Option<usize>, flat: &mut Vec<Flat>) -> NodeId {
    let zone = e.zone.unwrap_or(zone);
    let at = flat.len();
    let node = tree.new_leaf(e.style).expect("a layout node");
    flat.push(Flat { kind: e.kind, zone, parent, node });
    let kids: Vec<NodeId> = e.children.into_iter().map(|c| insert(tree, c, zone, Some(at), flat)).collect();
    tree.set_children(node, &kids).expect("layout children");
    node
}

pub fn lay_out(text: &TextSystem, s: f32, size: (f32, f32), speed: &str, zoom: &str) -> Laid {
    let b = Builder { text, s };
    let root = el(
        Style { display: Display::Flex, flex_direction: FlexDirection::Row, size: sq(size.0, size.1), ..Default::default() },
        Kind::Box,
        vec![b.sidebar(&PAGES, &LIBRARY), b.bar(speed, zoom), b.captions()],
    );
    let mut tree: TaffyTree<()> = TaffyTree::new();
    let mut flat = Vec::new();
    let root = insert(&mut tree, root, Zone::Bar, None, &mut flat);
    tree.compute_layout(root, Size { width: AvailableSpace::Definite(size.0), height: AvailableSpace::Definite(size.1) }).expect("the shell lays out");
    let mut items: Vec<Placed> = Vec::with_capacity(flat.len());
    for (i, f) in flat.iter().enumerate() {
        let l = tree.layout(f.node).expect("a laid node");
        let (ox, oy) = f.parent.map_or((0.0, 0.0), |p| (items[p].rect.x0, items[p].rect.y0));
        let rect = Rect::new(ox + l.location.x, oy + l.location.y, ox + l.location.x + l.size.width, oy + l.location.y + l.size.height);
        let owner = if matches!(f.kind, Kind::Control(..)) { Some(i) } else { f.parent.and_then(|p| items[p].owner) };
        let glass_here = match &f.kind {
            Kind::Control(Ctl::Play, _) => Some(Plane::Top),
            Kind::Control(_, skin) if skin.glass.is_some() => Some(Plane::Glass),
            Kind::Brand | Kind::Joined => Some(Plane::Glass),
            _ => None,
        };
        let inherited = f.parent.map_or(Plane::Chrome, |p| items[p].plane);
        let plane = match (glass_here, inherited) {
            (Some(Plane::Top), _) | (_, Plane::Top) => Plane::Top,
            (Some(g), _) => g,
            (None, p) => p,
        };
        items.push(Placed { kind: f.kind.clone(), rect, zone: f.zone, plane, owner, parent: f.parent });
    }
    if let (Some(j), Some(p)) = (items.iter().position(|p| p.kind == Kind::Joined), items.iter().position(|p| matches!(p.kind, Kind::Control(Ctl::Play, _)))) {
        let (jr, pr) = (items[j].rect, items[p].rect);
        let off = (jr.x0 + jr.x1) * 0.5 - (pr.x0 + pr.x1) * 0.5;
        for i in 0..items.len() {
            let mut at = Some(i);
            while let Some(k) = at {
                if k == j {
                    items[i].rect = items[i].rect.translate(off, 0.0);
                    break;
                }
                at = items[k].parent;
            }
        }
    }
    let nodes = items.len();
    Laid { items, size, nodes }
}

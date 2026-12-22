use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{InterfaceScale, Shape, Target, auto_scale};
use crate::layout::{GridMetrics, PageId, Placement, PlacementId, Rect};
use crate::pages::Pages;

pub const NO_PAGE: &str = "The page to export is not among the pages";
pub const NO_PLACEMENT: &str = "The widget to export is not on its page";
pub const MAP_TILE: PlacementId = PlacementId(0);
pub const LEAST_PLACED: f32 = 0.08;
pub const TILE_ROOM: [f32; 2] = [360.0, 230.0];
pub const BESIDE_SHARE: f32 = 1.0 / 3.0;
pub const BELOW_SHARE: f32 = 0.42;
pub const CORNER_SHARE: f32 = 0.3;
pub const STAMP_SHARE: f32 = 0.12;
pub const STEP_SHARE: f32 = 1.0 / 24.0;
const TOUCH: f32 = 1e-3;
const SNAP_SHARE: f32 = 0.014;
const SNAP_LINES: [f32; 5] = [0.0, 1.0 / 3.0, 0.5, 2.0 / 3.0, 1.0];
const WIDE_ASPECT: f32 = 1.2;
const TALL_ASPECT: f32 = 0.8;
const WIDE_READING: [f32; 2] = [1.5, 2.0];
const TALL_READING: f32 = 1080.0 / super::TALL_LAYOUT_WIDTH;
const SQUARE_READING: f32 = 1080.0 / super::SQUARE_LAYOUT_WIDTH;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placed {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Placed {
    pub const WHOLE: Placed = Placed { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn clamped(self) -> Self {
        let (w, h) = (self.w.clamp(LEAST_PLACED, 1.0), self.h.clamp(LEAST_PLACED, 1.0));
        Placed { x: self.x.clamp(0.0, 1.0 - w), y: self.y.clamp(0.0, 1.0 - h), w, h }
    }

    pub fn moved(self, by: [f32; 2]) -> Self {
        Placed { x: self.x + by[0], y: self.y + by[1], ..self }.clamped()
    }

    fn overlaps(self, other: Placed) -> bool {
        self.x + TOUCH < other.right() && other.x + TOUCH < self.right() && self.y + TOUCH < other.bottom() && other.y + TOUCH < self.bottom()
    }

    fn turned(self) -> Placed {
        Placed { x: self.y, y: self.x, w: self.h, h: self.w }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Arrange {
    #[default]
    Grid,
    Page,
    Viewport,
    Beside,
    Corners,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Edges {
    pub left: bool,
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tile {
    pub placement: Placement,
    pub opened: Placement,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<(PageId, PlacementId)>,
}

impl Tile {
    pub fn of(placement: Placement, from: Option<PageId>) -> Self {
        let from = from.map(|page| (page, placement.id));
        Tile { opened: placement.clone(), placement, from }
    }

    pub fn id(&self) -> PlacementId {
        self.placement.id
    }

    pub fn edited(&self) -> bool {
        self.placement != self.opened
    }

    fn renamed(mut self, id: PlacementId) -> Self {
        self.placement.id = id;
        self.opened.id = id;
        self
    }
}

type Hand = Vec<(PlacementId, Placed)>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Board {
    pub map: bool,
    pub tiles: Vec<Tile>,
    pub shown: Option<Vec<PlacementId>>,
    pub arrange: Arrange,
    pub hand: BTreeMap<Shape, Hand>,
}

pub struct Sheet<'a> {
    pub grid: GridMetrics,
    pub band: f32,
    pub least: &'a dyn Fn(&Placement) -> u16,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Laid {
    pub map: Option<Rect>,
    pub widgets: Vec<(PlacementId, Rect)>,
    pub scale: f32,
    pub stamp_left: bool,
}

impl Laid {
    pub fn rect(&self, id: PlacementId) -> Option<Rect> {
        if id == MAP_TILE && self.map.is_some() {
            return self.map;
        }
        self.widgets.iter().find(|(held, _)| *held == id).map(|(_, rect)| *rect)
    }

    pub fn over(&self, at: [f32; 2]) -> Option<PlacementId> {
        let inside = |rect: &Rect| at[0] >= rect.x && at[1] >= rect.y && at[0] <= rect.x + rect.w && at[1] <= rect.y + rect.h;
        self.widgets.iter().rev().find(|(_, rect)| inside(rect)).map(|(id, _)| *id).or_else(|| self.map.as_ref().filter(|rect| inside(rect)).map(|_| MAP_TILE))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    room: [f32; 2],
    gap: f32,
}

impl Stage {
    pub fn rect(self, id: PlacementId, at: Placed) -> Rect {
        let [width, height] = self.room;
        if id == MAP_TILE {
            let (left, top) = ((at.x * width).round(), (at.y * height).round());
            return Rect { x: left, y: top, w: (at.right() * width).round() - left, h: (at.bottom() * height).round() - top };
        }
        let half = self.gap / 2.0;
        let (across, down) = (width - self.gap, height - self.gap);
        let (left, top) = ((half + at.x * across + half).round(), (half + at.y * down + half).round());
        let (right, bottom) = ((half + at.right() * across - half).round(), (half + at.bottom() * down - half).round());
        Rect { x: left, y: top, w: (right - left).max(1.0), h: (bottom - top).max(1.0) }
    }

    pub fn placed(self, rect: Rect) -> Placed {
        let half = self.gap / 2.0;
        let (across, down) = ((self.room[0] - self.gap).max(1.0), (self.room[1] - self.gap).max(1.0));
        Placed { x: (rect.x - self.gap) / across, y: (rect.y - self.gap) / down, w: (rect.w + half + half) / across, h: (rect.h + half + half) / down }.clamped()
    }
}

pub fn reading(size: [u32; 2]) -> [f32; 2] {
    let aspect = size[0].max(1) as f32 / size[1].max(1) as f32;
    if aspect >= WIDE_ASPECT {
        WIDE_READING
    } else if aspect <= TALL_ASPECT {
        [TALL_READING; 2]
    } else {
        [SQUARE_READING; 2]
    }
}

pub fn capacity(size: [u32; 2]) -> usize {
    let scale = auto_scale(size) * reading(size)[0];
    let across = (size[0] as f32 / (scale * TILE_ROOM[0])).floor().max(1.0);
    let down = (size[1] as f32 / (scale * TILE_ROOM[1])).floor().max(1.0);
    (across * down) as usize
}

fn reads(size: [f32; 2]) -> f32 {
    (size[0] / TILE_ROOM[0]).min(size[1] / TILE_ROOM[1])
}

fn grid(region: Placed, count: usize, size: [f32; 2]) -> Vec<Placed> {
    let score = |columns: usize| {
        let rows = count.div_ceil(columns);
        reads([region.w * size[0] / columns as f32, region.h * size[1] / rows as f32])
    };
    let Some(columns) = (1..=count).max_by(|a, b| score(*a).total_cmp(&score(*b)).then(b.cmp(a))) else { return Vec::new() };
    let rows = count.div_ceil(columns);
    (0..count)
        .map(|at| {
            let (row, column) = (at / columns, at % columns);
            let across = if row + 1 == rows { count - row * columns } else { columns };
            let (w, h) = (region.w / across as f32, region.h / rows as f32);
            Placed { x: region.x + w * column as f32, y: region.y + h * row as f32, w, h }
        })
        .collect()
}

fn corners(count: usize) -> Vec<Placed> {
    let right = count.div_ceil(2);
    (0..count)
        .map(|at| {
            let (left, row) = (at % 2 == 1, at / 2);
            let side = if left { count - right } else { right };
            let h = CORNER_SHARE.min(1.0 / side as f32);
            let y = if side > 1 { (1.0 - h) * row as f32 / (side - 1) as f32 } else { 0.0 };
            Placed { x: if left { 0.0 } else { 1.0 - CORNER_SHARE }, y, w: CORNER_SHARE, h }
        })
        .collect()
}

fn filled(hand: &mut Hand, hole: Placed) {
    let near = |a: f32, b: f32| (a - b).abs() <= TOUCH;
    let spread = |places: &[Placed], hole: Placed, before: bool| -> Option<Vec<usize>> {
        let beside: Vec<usize> = places
            .iter()
            .enumerate()
            .filter(|(_, at)| near(if before { at.right() } else { at.x }, if before { hole.x } else { hole.right() }) && at.y >= hole.y - TOUCH && at.bottom() <= hole.bottom() + TOUCH)
            .map(|(index, _)| index)
            .collect();
        let covered: f32 = beside.iter().map(|index| places[*index].h).sum();
        near(covered, hole.h).then_some(beside).filter(|beside| !beside.is_empty())
    };
    for turned in [false, true] {
        let face = |at: Placed| if turned { at.turned() } else { at };
        let places: Vec<Placed> = hand.iter().map(|(_, at)| face(*at)).collect();
        let gone = face(hole);
        for before in [true, false] {
            let Some(beside) = spread(&places, gone, before) else { continue };
            for index in beside {
                let at = places[index];
                let grown = if before { Placed { w: at.w + gone.w, ..at } } else { Placed { x: gone.x, w: at.w + gone.w, ..at } };
                hand[index].1 = face(grown);
            }
            return;
        }
    }
}

fn seam(places: &[Placed], from: usize, line: f32) -> Vec<(usize, bool)> {
    let edge = |at: Placed| {
        if (at.x - line).abs() <= TOUCH {
            Some(false)
        } else if (at.right() - line).abs() <= TOUCH {
            Some(true)
        } else {
            None
        }
    };
    let Some(own) = edge(places[from]) else { return Vec::new() };
    let mut found = vec![(from, own)];
    if line <= TOUCH || line >= 1.0 - TOUCH {
        return found;
    }
    let (mut top, mut bottom) = (places[from].y, places[from].bottom());
    loop {
        let next = places.iter().enumerate().find_map(|(index, at)| {
            let meets = at.y + TOUCH < bottom && top + TOUCH < at.bottom();
            edge(*at).filter(|_| meets && !found.iter().any(|(held, _)| *held == index)).map(|side| (index, side))
        });
        let Some((index, side)) = next else { return found };
        (top, bottom) = (top.min(places[index].y), bottom.max(places[index].bottom()));
        found.push((index, side));
    }
}

fn pulled(places: &mut [Placed], from: usize, trailing: bool, to: f32) {
    let line = if trailing { places[from].right() } else { places[from].x };
    let seam = seam(places, from, line);
    let (mut least, mut most) = (0.0_f32, 1.0_f32);
    for (index, ends) in &seam {
        if *ends { least = least.max(places[*index].x + LEAST_PLACED) } else { most = most.min(places[*index].right() - LEAST_PLACED) }
    }
    if least > most {
        return;
    }
    let to = to.clamp(least, most);
    for (index, ends) in seam {
        let at = places[index];
        places[index] = if ends { Placed { w: to - at.x, ..at } } else { Placed { x: to, w: at.right() - to, ..at } };
    }
}

impl Board {
    pub fn map() -> Self {
        Board { map: true, arrange: Arrange::Beside, ..Board::default() }
    }

    pub fn widgets(tiles: Vec<Tile>) -> Self {
        Board { tiles, ..Board::default() }
    }

    pub fn opening(target: &Target, pages: &Pages) -> Result<Self, String> {
        let held = |page: &PageId| pages.placements_of(page).ok_or_else(|| format!("{NO_PAGE}: {}", page.0));
        match target {
            Target::Map => Ok(Board::map()),
            Target::Page(page) => {
                let mut placements: Vec<&Placement> = held(page)?.iter().collect();
                placements.sort_by_key(|placement| (placement.cell.y, placement.cell.x, placement.id));
                Ok(Board::widgets(placements.into_iter().map(|placement| Tile::of(placement.clone(), Some(page.clone()))).collect()))
            }
            Target::Widget(page, id) => {
                let placement = held(page)?.iter().find(|placement| placement.id == *id).ok_or_else(|| format!("{NO_PLACEMENT}: {}/{}", page.0, id.0))?;
                Ok(Board::widgets(vec![Tile::of(placement.clone(), Some(page.clone()))]))
            }
        }
    }

    pub fn tile(&self, id: PlacementId) -> Option<&Tile> {
        self.tiles.iter().find(|tile| tile.id() == id)
    }

    pub fn holds(&self, id: PlacementId) -> bool {
        (self.map && id == MAP_TILE) || self.tile(id).is_some()
    }

    pub fn shown(&self, size: [u32; 2]) -> Vec<PlacementId> {
        match &self.shown {
            Some(ids) => ids.iter().copied().filter(|id| self.tile(*id).is_some()).collect(),
            None if self.map => Vec::new(),
            None => {
                let whole = matches!(self.arrange, Arrange::Page | Arrange::Viewport);
                self.tiles.iter().map(Tile::id).take(if whole { usize::MAX } else { capacity(size) }).collect()
            }
        }
    }

    pub fn placements(&self, size: [u32; 2]) -> Vec<Placement> {
        self.shown(size).into_iter().filter_map(|id| self.tile(id).map(|tile| tile.placement.clone())).collect()
    }

    pub fn left_out(&self, laid: &Laid, size: [u32; 2]) -> Vec<PlacementId> {
        let [width, height] = size.map(|side| side as f32);
        let seen = |id| laid.rect(id).is_some_and(|rect| rect.x < width && rect.y < height && rect.x + rect.w > 0.0 && rect.y + rect.h > 0.0);
        let asked = self.shown.clone().unwrap_or_else(|| self.tiles.iter().map(|tile| tile.placement.id).collect());
        asked.into_iter().filter(|id| !seen(*id)).collect()
    }

    fn automatic(&self, size: [u32; 2]) -> Hand {
        let ids = self.shown(size);
        let px = size.map(|side| side as f32);
        let count = ids.len();
        if !self.map {
            return ids.into_iter().zip(grid(Placed::WHOLE, count, px)).collect();
        }
        let (map, places) = if count == 0 {
            (Placed::WHOLE, Vec::new())
        } else if self.arrange == Arrange::Corners {
            (Placed::WHOLE, corners(count))
        } else if size[1] > size[0] {
            let top = 1.0 - BELOW_SHARE;
            (Placed { h: top, ..Placed::WHOLE }, grid(Placed { y: top, h: BELOW_SHARE, ..Placed::WHOLE }, count, px))
        } else {
            let left = 1.0 - BESIDE_SHARE;
            (Placed { w: left, ..Placed::WHOLE }, grid(Placed { x: left, w: BESIDE_SHARE, ..Placed::WHOLE }, count, px))
        };
        std::iter::once((MAP_TILE, map)).chain(ids.into_iter().zip(places)).collect()
    }

    pub fn places(&self, shape: Shape, size: [u32; 2]) -> Hand {
        let Some(hand) = self.hand.get(&shape) else { return self.automatic(size) };
        let ids = self.shown(size);
        let mut places: Hand = hand.iter().copied().filter(|(id, _)| ids.contains(id) || (self.map && *id == MAP_TILE)).collect();
        if self.map && !places.iter().any(|(id, _)| *id == MAP_TILE) {
            places.insert(0, (MAP_TILE, Placed::WHOLE));
        }
        for id in ids {
            if !places.iter().any(|(held, _)| *held == id) {
                self.fit_in(&mut places, id, size);
            }
        }
        places
    }

    fn fit_in(&self, places: &mut Hand, id: PlacementId, size: [u32; 2]) {
        if self.map {
            let side = CORNER_SHARE;
            let far = 1.0 - side;
            let spots = [[far, 0.0], [0.0, 0.0], [far, far], [0.0, far], [far / 2.0, 0.0], [far / 2.0, far]].map(|[x, y]| Placed { x, y, w: side, h: side });
            let free = spots.into_iter().find(|spot| !places.iter().any(|(held, at)| *held != MAP_TILE && at.overlaps(*spot)));
            places.push((id, free.unwrap_or(Placed { x: far / 2.0, y: far / 2.0, w: side, h: side })));
            return;
        }
        let area = |at: &Placed| at.w * at.h;
        let Some(index) = (0..places.len()).max_by(|a, b| area(&places[*a].1).total_cmp(&area(&places[*b].1)).then(b.cmp(a))) else {
            places.push((id, Placed::WHOLE));
            return;
        };
        let at = places[index].1;
        let across = at.w * size[0] as f32 >= at.h * size[1] as f32;
        let (first, second) = if across {
            let w = at.w / 2.0;
            (Placed { w, ..at }, Placed { x: at.x + w, w, ..at })
        } else {
            let h = at.h / 2.0;
            (Placed { h, ..at }, Placed { y: at.y + h, h, ..at })
        };
        places[index].1 = first;
        places.push((id, second));
    }

    pub fn stage(&self, size: [u32; 2], sheet: &Sheet<'_>) -> Stage {
        let [width, height] = size.map(|side| side as f32);
        let band = if self.map { 0.0 } else { sheet.band };
        Stage { room: [width, (height - band).max(1.0)], gap: sheet.grid.gap * auto_scale(size) * reading(size)[0] }
    }

    fn whole_page(&self) -> bool {
        !self.map && matches!(self.arrange, Arrange::Page | Arrange::Viewport)
    }

    pub fn laid(&self, (shape, size, interface): (Shape, [u32; 2], InterfaceScale), sheet: &Sheet<'_>) -> Laid {
        if self.whole_page() && !self.hand.contains_key(&shape) {
            return self.laid_as_page(size, shape.reflow_base() * auto_scale(size) * interface.factor(), sheet);
        }
        let stage = self.stage(size, sheet);
        let mut map = None;
        let mut widgets = Vec::new();
        for (id, at) in self.places(shape, size) {
            let rect = stage.rect(id, at);
            if self.map && id == MAP_TILE { map = Some(rect) } else { widgets.push((id, rect)) }
        }
        let most = auto_scale(size) * reading(size)[1];
        let fits = widgets.iter().map(|(_, rect)| reads([rect.w, rect.h])).fold(most, f32::min);
        let [width, height] = size.map(|side| side as f32);
        let stamp = Rect { x: width * (1.0 - STAMP_SHARE), y: height * (1.0 - STAMP_SHARE), w: width * STAMP_SHARE, h: height * STAMP_SHARE };
        let covered = |rect: &Rect| rect.x < stamp.x + stamp.w && stamp.x < rect.x + rect.w && rect.y < stamp.y + stamp.h && stamp.y < rect.y + rect.h;
        let stamp_left = map.is_some() && widgets.iter().any(|(_, rect)| covered(rect));
        Laid { map, widgets, scale: fits * interface.factor(), stamp_left }
    }

    fn laid_as_page(&self, size: [u32; 2], reflow: f32, sheet: &Sheet<'_>) -> Laid {
        let room = (size[1] as f32 - sheet.band).max(0.0);
        let width = (size[0] as f32 / reflow).floor().max(1.0);
        let placements = self.placements(size);
        let arrangement = crate::layout::arranged(&placements, width as u32, sheet.grid, |placement| (sheet.least)(placement));
        let fits = self.arrange == Arrange::Page && arrangement.height * reflow > room;
        let scale = if fits { room / arrangement.height } else { reflow };
        let left = (size[0] as f32 - width * scale).max(0.0) / 2.0;
        let widgets = arrangement
            .widgets
            .iter()
            .map(|arranged| {
                let at = arranged.rect;
                let (x, y) = ((left + at.x * scale).round(), (at.y * scale).round());
                (arranged.id, Rect { x, y, w: (left + (at.x + at.w) * scale).round() - x, h: ((at.y + at.h) * scale).round() - y })
            })
            .collect();
        Laid { map: None, widgets, scale, stamp_left: false }
    }

    fn by_hand(&mut self, at: (Shape, [u32; 2], InterfaceScale), sheet: &Sheet<'_>) -> &mut Hand {
        let (shape, size, _) = at;
        let places = if self.whole_page() && !self.hand.contains_key(&shape) {
            let stage = self.stage(size, sheet);
            self.laid(at, sheet).widgets.into_iter().map(|(id, rect)| (id, stage.placed(rect))).collect()
        } else {
            self.places(shape, size)
        };
        self.hand.insert(shape, places);
        self.hand.get_mut(&shape).expect("just arranged by hand")
    }

    pub fn arranged(&self, shape: Shape, arrange: Arrange) -> Board {
        let mut next = self.clone();
        next.arrange = arrange;
        next.hand.remove(&shape);
        next
    }

    pub fn swapped(&self, at: (Shape, [u32; 2], InterfaceScale), sheet: &Sheet<'_>, a: PlacementId, b: PlacementId) -> Board {
        let mut next = self.clone();
        let (shape, size, _) = at;
        if !next.hand.contains_key(&shape) && !next.whole_page() && a != MAP_TILE && b != MAP_TILE {
            let mut ids = next.shown(size);
            if let (Some(from), Some(to)) = (ids.iter().position(|id| *id == a), ids.iter().position(|id| *id == b)) {
                ids.swap(from, to);
                next.shown = Some(ids);
            }
            return next;
        }
        let hand = next.by_hand(at, sheet);
        if let (Some(from), Some(to)) = (hand.iter().position(|(id, _)| *id == a), hand.iter().position(|(id, _)| *id == b)) {
            (hand[from].1, hand[to].1) = (hand[to].1, hand[from].1);
        }
        next
    }

    pub fn put(&self, at: (Shape, [u32; 2], InterfaceScale), sheet: &Sheet<'_>, id: PlacementId, placed: Placed) -> Board {
        let mut next = self.clone();
        let hand = next.by_hand(at, sheet);
        if let Some(index) = hand.iter().position(|(held, _)| *held == id) {
            let (held, _) = hand.remove(index);
            let front = if held == MAP_TILE { 0 } else { hand.len() };
            hand.insert(front, (held, placed.clamped()));
        }
        next
    }

    pub fn resized(&self, at: (Shape, [u32; 2], InterfaceScale), sheet: &Sheet<'_>, id: PlacementId, edges: Edges, by: [f32; 2]) -> Board {
        let mut next = self.clone();
        let hand = next.by_hand(at, sheet);
        let Some(index) = hand.iter().position(|(held, _)| *held == id) else { return next };
        let start = hand[index].1;
        let mut places: Vec<Placed> = hand.iter().map(|(_, at)| *at).collect();
        let lines = |across: bool| -> Vec<f32> {
            let others = hand.iter().filter(|(held, _)| *held != id).flat_map(|(_, at)| if across { [at.x, at.right()] } else { [at.y, at.bottom()] });
            SNAP_LINES.into_iter().chain(others).collect()
        };
        let snap = |value: f32, lines: &[f32]| lines.iter().copied().filter(|line| (line - value).abs() <= SNAP_SHARE).min_by(|a, b| (a - value).abs().total_cmp(&(b - value).abs())).unwrap_or(value);
        if edges.left || edges.right {
            let to = if edges.right { start.right() } else { start.x } + by[0];
            pulled(&mut places, index, edges.right, snap(to, &lines(true)));
        }
        if edges.top || edges.bottom {
            let to = if edges.bottom { start.bottom() } else { start.y } + by[1];
            let mut turned: Vec<Placed> = places.iter().map(|at| at.turned()).collect();
            pulled(&mut turned, index, edges.bottom, snap(to, &lines(false)));
            places = turned.into_iter().map(Placed::turned).collect();
        }
        for (held, placed) in hand.iter_mut().zip(places) {
            held.1 = placed;
        }
        next
    }

    pub fn snapped(&self, shape: Shape, size: [u32; 2], id: PlacementId, placed: Placed) -> Placed {
        let places = self.places(shape, size);
        let lines = |across: bool| -> Vec<f32> {
            let others = places.iter().filter(|(held, _)| *held != id && *held != MAP_TILE).flat_map(|(_, at)| if across { [at.x, at.right()] } else { [at.y, at.bottom()] });
            SNAP_LINES.into_iter().chain(others).collect()
        };
        let pull = |start: f32, length: f32, lines: Vec<f32>| {
            let offers = lines.iter().flat_map(|line| [line - start, line - (start + length), line - (start + length / 2.0)]);
            start + offers.filter(|by| by.abs() <= SNAP_SHARE).min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(0.0)
        };
        Placed { x: pull(placed.x, placed.w, lines(true)), y: pull(placed.y, placed.h, lines(false)), ..placed }.clamped()
    }

    pub fn without(&self, size: [u32; 2], id: PlacementId) -> Board {
        let mut next = self.clone();
        next.shown = Some(self.shown(size).into_iter().filter(|held| *held != id).collect());
        for hand in next.hand.values_mut() {
            if let Some(index) = hand.iter().position(|(held, _)| *held == id) {
                let (_, hole) = hand.remove(index);
                filled(hand, hole);
            }
        }
        next
    }

    pub fn fresh(&self) -> PlacementId {
        PlacementId(self.tiles.iter().map(|tile| tile.id().0).max().unwrap_or(0) + 1)
    }

    pub fn with(&self, size: [u32; 2], tile: Tile) -> (Board, PlacementId) {
        let mut next = self.clone();
        let id = if tile.id() == MAP_TILE || next.tile(tile.id()).is_some() { next.fresh() } else { tile.id() };
        next.tiles.push(tile.renamed(id));
        (next.showing(size, id), id)
    }

    pub fn showing(&self, size: [u32; 2], id: PlacementId) -> Board {
        let mut next = self.clone();
        let mut ids = self.shown(size);
        if !ids.contains(&id) {
            ids.push(id);
        }
        next.shown = Some(ids);
        let mut hands = std::mem::take(&mut next.hand);
        for hand in hands.values_mut().filter(|hand| !hand.iter().any(|(held, _)| *held == id)) {
            self.fit_in(hand, id, size);
        }
        next.hand = hands;
        next
    }

    pub fn changed(&self, id: PlacementId, placement: Placement) -> Board {
        let mut next = self.clone();
        if let Some(tile) = next.tiles.iter_mut().find(|tile| tile.id() == id) {
            tile.placement = Placement { id, cell: tile.placement.cell, ..placement };
        }
        next
    }

    pub fn kept(&self, size: [u32; 2]) -> Board {
        let shown = self.shown(size);
        let placed = |id: PlacementId| self.hand.values().flatten().any(|(held, _)| *held == id);
        Board { tiles: self.tiles.iter().filter(|tile| tile.edited() || shown.contains(&tile.id()) || placed(tile.id())).cloned().collect(), ..self.clone() }
    }

    pub fn over(&self, opened: &Board) -> Board {
        let mut tiles = opened.tiles.clone();
        let mut names: BTreeMap<PlacementId, PlacementId> = BTreeMap::from([(MAP_TILE, MAP_TILE)]);
        for tile in &self.tiles {
            let own = tiles.iter().position(|held| held.from.is_some() && held.from == tile.from && held.placement.view.kind == tile.placement.view.kind);
            if let Some(index) = own {
                let id = tiles[index].id();
                names.insert(tile.id(), id);
                tiles[index].placement = if tile.edited() { Placement { id, cell: tiles[index].placement.cell, ..tile.placement.clone() } } else { tiles[index].opened.clone() };
                continue;
            }
            if self.shown.as_ref().is_none_or(|ids| !ids.contains(&tile.id())) {
                continue;
            }
            let id = PlacementId(tiles.iter().map(|held| held.id().0).max().unwrap_or(0).max(tile.id().0) + 1);
            names.insert(tile.id(), id);
            tiles.push(tile.clone().renamed(id));
        }
        let shown = self.shown.as_ref().map(|ids| ids.iter().filter_map(|id| names.get(id).copied()).filter(|id| *id != MAP_TILE).collect());
        let hand = self.hand.iter().map(|(shape, hand)| (*shape, hand.iter().filter_map(|(id, at)| names.get(id).map(|id| (*id, *at))).collect())).collect();
        Board { map: self.map, tiles, shown, arrange: self.arrange, hand }
    }
}

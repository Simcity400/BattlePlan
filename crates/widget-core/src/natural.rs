use scene_style::FrameStyle;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Natural {
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub grows: bool,
}

impl Natural {
    pub const FILLS: Natural = Natural { width: None, height: None, grows: false };

    pub fn size(width: f32, height: f32) -> Self {
        Self { width: Some(width), height: Some(height), grows: false }
    }

    pub fn tall(height: f32) -> Self {
        Self { width: None, height: Some(height), grows: false }
    }

    pub fn wide(width: f32) -> Self {
        Self { width: Some(width), height: None, grows: false }
    }

    pub fn growing(self, grows: bool) -> Self {
        Self { grows, ..self }
    }

    pub fn at(self, factor: f32) -> Self {
        Self { width: self.width.map(|w| w * factor), height: self.height.map(|h| h * factor), ..self }
    }

    fn fills(self) -> bool {
        self.width.is_none() && self.height.is_none()
    }
}

pub fn column(frame: &FrameStyle, width: f32, natural: Option<Natural>) -> Option<f32> {
    (width > frame.column_max_width && natural.is_some_and(|n| n.width.is_some())).then_some(frame.column_max_width)
}

pub fn wide(frame: &FrameStyle, width: f32) -> bool {
    width >= frame.tile_width * frame.state_page_ratio
}

pub fn tall(frame: &FrameStyle, height: f32) -> bool {
    height >= frame.tile_height * frame.state_page_ratio
}

pub fn page(frame: &FrameStyle, (width, height): (f32, f32)) -> bool {
    width >= frame.tile_width && tall(frame, height)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reserve {
    Below(f32),
    Beside(f32),
}

impl Reserve {
    pub fn for_companion(whole: scene_marks::Rect, natural: Natural, gap: f32) -> Option<Self> {
        if natural.fills() {
            return Some(Reserve::Below(((whole.height() - gap) / 2.0).floor()));
        }
        let spare = |room: f32, need: Option<f32>| need.map(|need| room - need).filter(|&spare| spare > f32::midpoint(room, 0.0)).map(|spare| (spare - gap).floor());
        spare(whole.height(), natural.height).map(Reserve::Below).or_else(|| spare(whole.width(), natural.width).map(Reserve::Beside))
    }

    pub fn split(self, whole: scene_marks::Rect) -> (scene_marks::Rect, scene_marks::Rect) {
        match self {
            Reserve::Below(h) => {
                let y = (whole.y1 - h).max(whole.y0);
                (scene_marks::Rect::new(whole.x0, whole.y0, whole.x1, y), scene_marks::Rect::new(whole.x0, y, whole.x1, whole.y1))
            }
            Reserve::Beside(w) => {
                let x = (whole.x1 - w).max(whole.x0);
                (scene_marks::Rect::new(whole.x0, whole.y0, x, whole.y1), scene_marks::Rect::new(x, whole.y0, whole.x1, whole.y1))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Details {
    pub width: f32,
    pub least: (f32, f32),
}

impl Details {
    pub fn of(details: &scene_style::DetailsStyle) -> Self {
        Self { width: details.pane_width, least: (details.pane_least_width, details.pane_least_height) }
    }

    fn room(self, whole: scene_marks::Rect, natural: Natural, gap: f32) -> Option<Reserve> {
        let (least_w, least_h) = self.least;
        if natural.fills() {
            return (whole.width() - self.width - gap >= self.width).then_some(Reserve::Beside(self.width));
        }
        let beside = natural.width.map(|need| (whole.width() - need - gap).floor()).filter(|&spare| spare >= least_w);
        let below = natural.height.filter(|_| !natural.grows).map(|need| (whole.height() - need - gap).floor()).filter(|&spare| spare >= least_h);
        beside.map(Reserve::Beside).or_else(|| below.map(Reserve::Below))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub area: (f32, f32),
    pub tile: (f32, f32),
    pub lends: bool,
    pub details: Option<Details>,
    pub gap: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Lent,
    Details,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Plate {
    Whole(Option<(Reserve, Pane)>),
    Tile(f32, f32),
}

impl Plate {
    pub fn reserve(self) -> Option<(Reserve, Pane)> {
        match self {
            Plate::Whole(pane) => pane,
            Plate::Tile(..) => None,
        }
    }
}

pub fn plate(natural: Option<Natural>, chrome: (f32, f32), room: Room) -> Plate {
    let (width, height) = room.area;
    let Some(natural) = natural else { return Plate::Tile(room.tile.0.min(width), room.tile.1.min(height)) };
    let whole = scene_marks::Rect::new(0.0, 0.0, (width - chrome.0).max(0.0), (height - chrome.1).max(0.0));
    let lent = room.lends.then(|| Reserve::for_companion(whole, natural, room.gap)).flatten().map(|reserve| (reserve, Pane::Lent));
    Plate::Whole(lent.or_else(|| room.details?.room(whole, natural, room.gap).map(|reserve| (reserve, Pane::Details))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_its_content_leaves_mostly_empty_lends_the_room_to_a_companion_below_or_beside() {
        let whole = scene_marks::Rect::new(0.0, 0.0, 1600.0, 800.0);
        let at = |natural: Natural| Reserve::for_companion(whole, natural, 12.0);
        assert_eq!(at(Natural::size(900.0, 200.0)), Some(Reserve::Below(588.0)), "two rows at the top lend the room under them, less a gap");
        assert_eq!(at(Natural::tall(300.0)), Some(Reserve::Below(488.0)), "a race of few rows lends the room under it");
        assert_eq!(at(Natural::size(300.0, 700.0)), Some(Reserve::Beside(1288.0)), "a tall narrow list lends the room beside it");
        assert_eq!(at(Natural::size(1000.0, 750.0)), None, "content that fills most of the body keeps it");
        assert_eq!(at(Natural::FILLS), Some(Reserve::Below(394.0)), "a chart grows with any room, so it shares the body with its companion half and half");
        let (body, band) = Reserve::Below(588.0).split(whole);
        assert_eq!((body, band), (scene_marks::Rect::new(0.0, 0.0, 1600.0, 212.0), scene_marks::Rect::new(0.0, 212.0, 1600.0, 800.0)), "the widget keeps the top and the companion takes the band under it");
        let (body, band) = Reserve::Beside(1288.0).split(whole);
        assert_eq!((body, band), (scene_marks::Rect::new(0.0, 0.0, 312.0, 800.0), scene_marks::Rect::new(312.0, 0.0, 1600.0, 800.0)));
    }

    #[test]
    fn an_expanded_plate_is_the_whole_area_and_the_room_its_content_leaves_goes_to_a_lent_pane_then_to_details() {
        let details = Details { width: 360.0, least: (280.0, 140.0) };
        let room = Room { area: (1600.0, 880.0), tile: (520.0, 280.0), lends: false, details: None, gap: 12.0 };
        let chrome = (24.0, 80.0);
        let at = |natural: Option<Natural>, room: Room| plate(natural, chrome, room);
        for natural in [Natural::size(700.5, 400.0), Natural::size(300.0, 120.0), Natural::size(2400.0, 2000.0), Natural::tall(300.0), Natural::FILLS, Natural::size(700.0, 300.0).growing(true)] {
            assert_eq!(at(Some(natural), room), Plate::Whole(None), "{natural:?} lies at the top left of the whole area, never on a plate fitted to it and centred in an empty page");
        }
        assert_eq!(at(None, room), Plate::Tile(520.0, 280.0), "a body that says nothing stays the size of its tile");
        let lent = Room { lends: true, details: Some(details), ..room };
        assert_eq!(at(Some(Natural::size(700.0, 200.0)), lent), Plate::Whole(Some((Reserve::Below(588.0), Pane::Lent))), "content leaving most of the area empty lends it to its companion");
        assert_eq!(at(Some(Natural::FILLS), lent), Plate::Whole(Some((Reserve::Below(394.0), Pane::Lent))), "a chart shares the area with its companion");
        assert_eq!(at(Some(Natural::size(1000.0, 700.0)), lent), Plate::Whole(Some((Reserve::Beside(564.0), Pane::Details))), "content filling most of the area for a companion leaves the room beside it to its details");
        let own = Room { details: Some(details), ..room };
        assert_eq!(at(Some(Natural::size(700.0, 300.0).growing(true)), own), Plate::Whole(Some((Reserve::Beside(864.0), Pane::Details))), "a table that grows down the page docks its details in the room beside its columns");
        assert_eq!(at(Some(Natural::tall(300.0)), own), Plate::Whole(Some((Reserve::Below(488.0), Pane::Details))), "a race across the width docks them below its rows");
        assert_eq!(at(Some(Natural::FILLS), own), Plate::Whole(Some((Reserve::Beside(360.0), Pane::Details))), "a chart gives a reading column beside it");
        assert_eq!(at(Some(Natural::size(1400.0, 700.0).growing(true)), own), Plate::Whole(None), "content that leaves no room for a reading keeps the area");
        assert_eq!(at(None, own), Plate::Tile(520.0, 280.0), "a body that says nothing has no details");
    }
}

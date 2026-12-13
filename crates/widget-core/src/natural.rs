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
pub struct Room {
    pub area: (f32, f32),
    pub tile: (f32, f32),
    pub companion: bool,
    pub gap: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Plate {
    Lends(Reserve),
    Fitted(f32, f32),
}

pub fn plate(natural: Option<Natural>, chrome: (f32, f32), room: Room) -> Plate {
    let (width, height) = room.area;
    let whole = scene_marks::Rect::new(0.0, 0.0, (width - chrome.0).max(0.0), (height - chrome.1).max(0.0));
    if let Some(reserve) = natural.filter(|_| room.companion).and_then(|natural| Reserve::for_companion(whole, natural, room.gap)) {
        return Plate::Lends(reserve);
    }
    let fit = |wants: Option<f32>, chrome: f32, tile: f32, area: f32| wants.map_or(area, |wants| (wants + chrome).ceil().max(tile)).min(area);
    match natural {
        None => Plate::Fitted(room.tile.0.min(width), room.tile.1.min(height)),
        Some(natural) => Plate::Fitted(fit(natural.width, chrome.0, room.tile.0, width), if natural.grows { height } else { fit(natural.height, chrome.1, room.tile.1, height) }),
    }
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
    fn an_expanded_plate_fits_its_content_between_its_tile_and_the_area_unless_it_lends_room_to_a_companion() {
        let room = Room { area: (1600.0, 880.0), tile: (520.0, 280.0), companion: false, gap: 12.0 };
        let chrome = (24.0, 80.0);
        let at = |natural: Option<Natural>, room: Room| plate(natural, chrome, room);
        assert_eq!(at(Some(Natural::size(700.5, 400.0)), room), Plate::Fitted(725.0, 480.0), "a table's plate is its columns and rows with the frame around them, whole pixels up");
        assert_eq!(at(Some(Natural::size(300.0, 120.0)), room), Plate::Fitted(520.0, 280.0), "never smaller than its tile");
        assert_eq!(at(Some(Natural::size(2400.0, 2000.0)), room), Plate::Fitted(1600.0, 880.0), "and never larger than the area, where it scrolls");
        assert_eq!(at(Some(Natural::tall(300.0)), room), Plate::Fitted(1600.0, 380.0), "a race takes the width, its bars growing with it, and the height of its rows");
        assert_eq!(at(Some(Natural::FILLS), room), Plate::Fitted(1600.0, 880.0), "a chart grows with its frame, so it keeps the whole area");
        assert_eq!(at(Some(Natural::size(700.0, 300.0).growing(true)), room), Plate::Fitted(724.0, 880.0), "a table a page shows more rows of keeps the area's height");
        assert_eq!(at(None, room), Plate::Fitted(520.0, 280.0), "a body that says nothing stays the size of its tile");
        let lent = Room { companion: true, ..room };
        assert_eq!(at(Some(Natural::size(700.0, 200.0)), lent), Plate::Lends(Reserve::Below(588.0)), "content leaving most of the area empty lends it to its companion, the plate keeping the area");
        assert_eq!(at(Some(Natural::FILLS), lent), Plate::Lends(Reserve::Below(394.0)), "a chart shares the area with its companion");
        assert_eq!(at(Some(Natural::size(1000.0, 700.0)), lent), Plate::Fitted(1024.0, 780.0), "content filling most of the area keeps its plate fitted");
        assert_eq!(at(None, lent), Plate::Fitted(520.0, 280.0), "a body that says nothing lends nothing");
    }
}

use scene_style::FrameStyle;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Natural {
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub grows: bool,
    pub aspect: Option<f32>,
}

impl Natural {
    pub const FILLS: Natural = Natural { width: None, height: None, grows: false, aspect: None };

    pub fn size(width: f32, height: f32) -> Self {
        Self { width: Some(width), height: Some(height), ..Self::FILLS }
    }

    pub fn tall(height: f32) -> Self {
        Self { height: Some(height), ..Self::FILLS }
    }

    pub fn wide(width: f32) -> Self {
        Self { width: Some(width), ..Self::FILLS }
    }

    pub fn chart(max_aspect: f32) -> Self {
        Self { aspect: Some(max_aspect).filter(|aspect| aspect.is_finite() && *aspect > 0.0), ..Self::FILLS }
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

    pub fn held(self, body: scene_marks::Rect) -> scene_marks::Rect {
        match self.aspect.filter(|_| self.fills()) {
            Some(aspect) => scene_marks::Rect::new(body.x0, body.y0, body.x1, body.y1.min(body.y0 + (body.width() * aspect).floor())),
            None => body,
        }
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

const COMPANION_SHARE: f32 = 1.0 / 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reserve {
    Below(f32),
    Beside(f32),
}

impl Reserve {
    pub fn for_companion(whole: scene_marks::Rect, natural: Natural, gap: f32) -> Option<Self> {
        if natural.fills() {
            let half = ((whole.height() - gap) / 2.0).floor();
            let past = natural.aspect.map_or(half, |aspect| (whole.height() - gap - (whole.width() * aspect).floor()).floor());
            return Some(Reserve::Below(half.max(past)));
        }
        let spare = |room: f32, need: Option<f32>| need.map(|need| room - need).filter(|&spare| spare >= room * COMPANION_SHARE).map(|spare| (spare - gap).floor());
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
    pub lines: usize,
}

impl Details {
    pub fn of(details: &scene_style::DetailsStyle) -> Self {
        Self { width: details.pane_width, least: (details.pane_least_width, details.pane_least_height), lines: usize::try_from(details.pane_least_lines_count).unwrap_or(usize::MAX) }
    }

    pub fn holds(self, lines: usize) -> bool {
        lines >= self.lines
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
    pub column_least: f32,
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
    Whole,
    Pane(Reserve, Pane),
    Column(f32),
}

impl Plate {
    pub fn reserve(self) -> Option<(Reserve, Pane)> {
        match self {
            Plate::Pane(reserve, pane) => Some((reserve, pane)),
            Plate::Whole | Plate::Column(_) => None,
        }
    }

    pub fn column(self) -> Option<f32> {
        match self {
            Plate::Column(width) => Some(width),
            Plate::Whole | Plate::Pane(..) => None,
        }
    }

    pub fn unpaned(self) -> Self {
        match self {
            Plate::Pane(..) => Plate::Whole,
            plate => plate,
        }
    }
}

pub fn plate(natural: Option<Natural>, chrome: (f32, f32), room: Room) -> Plate {
    let (width, height) = room.area;
    let Some(natural) = natural else { return Plate::Whole };
    let whole = scene_marks::Rect::new(0.0, 0.0, (width - chrome.0).max(0.0), (height - chrome.1).max(0.0));
    let lent = || room.lends.then(|| Reserve::for_companion(whole, natural, room.gap)).flatten().map(|reserve| Plate::Pane(reserve, Pane::Lent));
    let docked = || room.details?.room(whole, natural, room.gap).map(|reserve| Plate::Pane(reserve, Pane::Details));
    let column = || natural.width.map(|need| (need.max(room.column_least) + chrome.0).ceil()).filter(|&column| column < width).map(Plate::Column);
    lent().or_else(docked).or_else(column).unwrap_or(Plate::Whole)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_leaving_a_third_of_the_body_lends_it_to_a_companion_below_or_beside() {
        let whole = scene_marks::Rect::new(0.0, 0.0, 1600.0, 800.0);
        let at = |natural: Natural| Reserve::for_companion(whole, natural, 12.0);
        assert_eq!(at(Natural::size(900.0, 200.0)), Some(Reserve::Below(588.0)), "two rows at the top lend the room under them, less a gap");
        assert_eq!(at(Natural::tall(300.0)), Some(Reserve::Below(488.0)), "a race of few rows lends the room under it");
        assert_eq!(at(Natural::size(1000.0, 520.0)), Some(Reserve::Below(268.0)), "a third of the height is room enough for a companion");
        assert_eq!(at(Natural::size(1100.0, 540.0)), None, "less than a third either way keeps it");
        assert_eq!(at(Natural::size(300.0, 700.0)), Some(Reserve::Beside(1288.0)), "a tall narrow list lends the room beside it");
        assert_eq!(at(Natural::size(1060.0, 700.0)), Some(Reserve::Beside(528.0)), "a third of the width beside capped bars goes to the companion");
        assert_eq!(at(Natural::size(1100.0, 750.0)), None, "content that fills two thirds of the body both ways keeps it");
        assert_eq!(at(Natural::FILLS), Some(Reserve::Below(394.0)), "a chart grows with any room, so it shares the body with its companion half and half");
        assert_eq!(at(Natural::chart(0.66)), Some(Reserve::Below(394.0)), "a chart held to its aspect still gives its companion half a short window");
        let tall = scene_marks::Rect::new(0.0, 0.0, 1600.0, 3000.0);
        assert_eq!(Reserve::for_companion(tall, Natural::chart(0.66), 12.0), Some(Reserve::Below(1932.0)), "in a tall window the chart stops at its aspect and the companion takes the rest");
        let (body, band) = Reserve::Below(588.0).split(whole);
        assert_eq!((body, band), (scene_marks::Rect::new(0.0, 0.0, 1600.0, 212.0), scene_marks::Rect::new(0.0, 212.0, 1600.0, 800.0)), "the widget keeps the top and the companion takes the band under it");
        let (body, band) = Reserve::Beside(1288.0).split(whole);
        assert_eq!((body, band), (scene_marks::Rect::new(0.0, 0.0, 312.0, 800.0), scene_marks::Rect::new(312.0, 0.0, 1600.0, 800.0)));
    }

    #[test]
    fn a_chart_held_to_its_aspect_takes_the_width_and_stops_short_of_stretching_down_a_tall_body() {
        let body = scene_marks::Rect::new(10.0, 20.0, 1610.0, 3020.0);
        assert_eq!(Natural::chart(0.66).held(body), scene_marks::Rect::new(10.0, 20.0, 1610.0, 1076.0), "a tall window gains room below the chart, not a taller chart");
        let short = scene_marks::Rect::new(0.0, 0.0, 1600.0, 800.0);
        assert_eq!(Natural::chart(0.66).held(short), short, "a body shorter than the aspect is the chart's whole");
        assert_eq!(Natural::FILLS.held(body), body, "a body with no aspect fills");
        assert_eq!(Natural::size(900.0, 300.0).held(body), body, "content with a size of its own is laid as before");
        assert_eq!(Natural::chart(f32::NAN), Natural::FILLS, "an aspect that is not a number holds nothing");
    }

    #[test]
    fn an_expanded_plate_is_the_whole_area_and_its_room_goes_to_a_companion_then_a_reading_then_a_centred_column() {
        let details = Details { width: 360.0, least: (280.0, 140.0), lines: 3 };
        let room = Room { area: (1600.0, 880.0), column_least: 560.0, lends: false, details: None, gap: 12.0 };
        let chrome = (24.0, 80.0);
        let at = |natural: Option<Natural>, room: Room| plate(natural, chrome, room);
        assert_eq!(at(None, room), Plate::Whole, "a body that says nothing fills the plate, so its sentence takes the page's empty-state role and sits centred");
        for natural in [Natural::tall(300.0), Natural::FILLS, Natural::chart(0.66), Natural::size(2400.0, 2000.0)] {
            assert_eq!(at(Some(natural), room), Plate::Whole, "{natural:?} runs across the width, so it keeps the whole area");
        }
        assert_eq!(at(Some(Natural::size(700.5, 400.0)), room), Plate::Column(725.0), "content with a width of its own and nothing beside it lies in a centred column with its header and foot");
        assert_eq!(at(Some(Natural::size(300.0, 120.0)), room), Plate::Column(584.0), "its body never narrower than a tile, so it stays a page and the header keeps its controls");
        assert_eq!(at(Some(Natural::size(1590.0, 700.0)), room), Plate::Whole, "content as wide as the area keeps it");
        let lent = Room { lends: true, details: Some(details), ..room };
        assert_eq!(at(Some(Natural::size(700.0, 200.0)), lent), Plate::Pane(Reserve::Below(588.0), Pane::Lent), "content leaving a third of the area empty lends it to its companion");
        assert_eq!(at(Some(Natural::FILLS), lent), Plate::Pane(Reserve::Below(394.0), Pane::Lent), "a chart shares the area with its companion");
        assert_eq!(at(Some(Natural::size(1100.0, 700.0)), lent), Plate::Pane(Reserve::Beside(464.0), Pane::Details), "content filling the area for a companion leaves the room beside it to its reading");
        let own = Room { details: Some(details), ..room };
        assert_eq!(at(Some(Natural::size(700.0, 300.0).growing(true)), own), Plate::Pane(Reserve::Beside(864.0), Pane::Details), "a table that grows down the page docks its reading in the room beside its columns");
        assert_eq!(at(Some(Natural::tall(300.0)), own), Plate::Pane(Reserve::Below(488.0), Pane::Details), "a race across the width docks it below its rows");
        assert_eq!(at(Some(Natural::FILLS), own), Plate::Pane(Reserve::Beside(360.0), Pane::Details), "a chart gives a reading column beside it");
        assert_eq!(at(Some(Natural::size(1400.0, 700.0).growing(true)), own), Plate::Column(1424.0), "content that leaves no room for a reading is centred");
        assert_eq!(at(None, own), Plate::Whole, "a body that says nothing has no reading");
        assert!(details.holds(3) && !details.holds(2), "a reading of fewer than three lines docks nothing, so the room goes to the content");
        assert_eq!(Plate::Pane(Reserve::Below(10.0), Pane::Lent).unpaned(), Plate::Whole, "a pane waits until the expansion settles, the content's place does not");
        assert_eq!(Plate::Column(700.0).unpaned(), Plate::Column(700.0));
    }
}

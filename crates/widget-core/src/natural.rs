use scene_style::FrameStyle;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Natural {
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub grows: bool,
    pub aspect: Option<f32>,
    pub every: Option<f32>,
    pub stretches: bool,
    pub scrolls: bool,
}

impl Natural {
    pub const FILLS: Natural = Natural { width: None, height: None, grows: false, aspect: None, every: None, stretches: false, scrolls: false };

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

    pub fn scrolling(self, scrolls: bool) -> Self {
        Self { scrolls, ..self }
    }

    pub fn stretching(self, stretches: bool) -> Self {
        Self { stretches, ..self }
    }

    pub fn every(self, every: Option<f32>) -> Self {
        Self { every, ..self }
    }

    pub fn at(self, factor: f32) -> Self {
        Self { width: self.width.map(|w| w * factor), height: self.height.map(|h| h * factor), every: self.every.map(|h| h * factor), ..self }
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
    (width > frame.column_max_width && natural.is_some_and(|n| n.width.is_some() && !n.stretches)).then_some(frame.column_max_width)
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
    pub fn for_companion(whole: scene_marks::Rect, natural: Natural, (gap, share): (f32, f32), aspect: f32) -> Option<Self> {
        if natural.fills() {
            let half = f32::midpoint(whole.height() - gap, 0.0).floor();
            let past = natural.aspect.map_or(half, |aspect| (whole.height() - gap - (whole.width() * aspect).floor()).floor());
            return Some(Reserve::Below(half.max(past)));
        }
        let spare = |room: f32, need: Option<f32>| need.map(|need| room - need).filter(|&spare| spare >= room * share).map(|spare| (spare - gap).floor());
        let beside = spare(whole.width(), natural.width);
        if natural.every.is_some_and(|every| every <= whole.height()) {
            return beside.map(Reserve::Beside);
        }
        let charted = |w: f32, h: f32| if w * aspect <= h { w * w * aspect } else { h / aspect * h };
        match (spare(whole.height(), natural.height), beside) {
            (Some(below), Some(beside)) if charted(beside, whole.height()) > charted(whole.width(), below) => Some(Reserve::Beside(beside)),
            (Some(below), _) => Some(Reserve::Below(below)),
            (None, beside) => beside.map(Reserve::Beside),
        }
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
    pub wants: f32,
}

impl Details {
    pub fn of(details: &scene_style::DetailsStyle) -> Self {
        let lines = usize::try_from(details.pane_least_lines_count).unwrap_or(usize::MAX);
        Self { width: details.pane_width, least: (details.pane_least_width, details.pane_least_height), lines, wants: details.pane_least_height }
    }

    pub fn reading(self, lines: usize) -> Self {
        let line = self.least.1 / self.lines.max(1) as f32;
        Self { wants: (line * lines as f32).ceil().max(self.least.1), ..self }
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
        let below = natural.height.filter(|_| !natural.grows).map(|need| (whole.height() - need - gap).floor()).filter(|&spare| spare >= least_h.max(self.wants));
        beside.map(Reserve::Beside).or_else(|| below.map(Reserve::Below))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grow {
    pub most: f32,
    pub list: f32,
    pub chart: f32,
    pub step: f32,
    pub shared: f32,
}

impl Grow {
    pub const NONE: Grow = Grow { most: 1.0, list: 1.0, chart: 1.0, step: 1.0, shared: 1.0 };

    pub fn of(frame: &FrameStyle) -> Self {
        Self { most: frame.grow_most_ratio, list: frame.grow_list_ratio, chart: frame.grow_chart_ratio, step: frame.grow_step_ratio, shared: frame.grow_type_ratio }
    }

    pub fn by(self, natural: Natural, (width, height): (f32, f32)) -> f32 {
        let fit = |need: Option<f32>, room: f32| need.filter(|&need| need > 0.0).map_or(f32::INFINITY, |need| room / need);
        let across = fit(natural.width, width);
        let grown = if natural.fills() {
            self.chart
        } else {
            let down = fit(if natural.grows { natural.every } else { natural.height }, height);
            let cut = natural.grows && !(natural.every.is_some() && down >= 1.0);
            let most = if cut { self.list } else { self.most };
            let fitted = if down >= 1.0 { across.min(down).min(most) } else { across.min(self.list) };
            if natural.scrolls { fitted.max(across.min(self.shared)) } else { fitted }
        };
        let step = if self.step > 0.0 { self.step } else { 1.0 };
        if grown.is_finite() { ((grown / step + f32::EPSILON.sqrt()).floor() * step).max(1.0) } else { 1.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub area: (f32, f32),
    pub column_least: f32,
    pub aspect: f32,
    pub lends: bool,
    pub details: Option<Details>,
    pub gap: f32,
    pub companion: f32,
    pub grow: Grow,
}

impl Room {
    pub fn of(area: (f32, f32), lends: bool, gap: f32, styles: &scene_style::FamilyStyles) -> Self {
        Self { area, column_least: styles.frame.tile_width, aspect: styles.time_chart.max_aspect, lends, details: Some(Details::of(&styles.details)), gap, companion: styles.frame.companion_ratio, grow: Grow::of(&styles.frame) }
    }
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
    Read(f32, f32),
}

impl Plate {
    pub fn reserve(self) -> Option<(Reserve, Pane)> {
        match self {
            Plate::Pane(reserve, pane) => Some((reserve, pane)),
            Plate::Read(_, reading) => Some((Reserve::Beside(reading), Pane::Details)),
            Plate::Whole | Plate::Column(_) => None,
        }
    }

    pub fn column(self) -> Option<f32> {
        match self {
            Plate::Column(width) | Plate::Read(width, _) => Some(width),
            Plate::Whole | Plate::Pane(..) => None,
        }
    }
}

pub fn plate(natural: Option<Natural>, chrome: (f32, f32), room: Room) -> Plate {
    let (width, height) = room.area;
    let Some(natural) = natural else { return Plate::Whole };
    let whole = scene_marks::Rect::new(0.0, 0.0, (width - chrome.0).max(0.0), (height - chrome.1).max(0.0));
    let grow = room.grow.by(natural, (whole.width(), whole.height()));
    let shared = natural.at(grow.min(room.grow.shared.max(1.0)));
    let base = natural;
    let natural = natural.at(grow);
    let lent = || room.lends.then(|| Reserve::for_companion(whole, shared, (room.gap, room.companion), room.aspect)).flatten().map(|reserve| Plate::Pane(reserve, Pane::Lent));
    let centred = |need: f32| (need.max(room.column_least) + chrome.0).ceil();
    let docked = || {
        let details = room.details?;
        let step = room.grow.step.max(f32::EPSILON);
        let mut g = grow.min(room.grow.shared.max(1.0));
        let (reserve, shared) = loop {
            let at = base.at(g);
            if let Some(reserve) = details.room(whole, at, room.gap) {
                break (reserve, at);
            }
            if g <= 1.0 {
                return None;
            }
            g = (g - step).max(1.0);
        };
        let read = shared.width.filter(|_| !natural.stretches && matches!(reserve, Reserve::Beside(_))).map(|need| centred(need + room.gap + details.width)).filter(|&column| column < width);
        Some(read.map_or(Plate::Pane(reserve, Pane::Details), |column| Plate::Read(column, details.width)))
    };
    let column = || natural.width.filter(|_| !natural.stretches).map(centred).filter(|&column| column < width).map(Plate::Column);
    lent().or_else(docked).or_else(column).unwrap_or(Plate::Whole)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_leaving_a_third_of_the_body_lends_it_to_a_companion_below_or_beside() {
        let whole = scene_marks::Rect::new(0.0, 0.0, 1600.0, 800.0);
        let at = |natural: Natural| Reserve::for_companion(whole, natural, (12.0, 1.0 / 3.0), 0.66);
        assert_eq!(at(Natural::size(900.0, 200.0)), Some(Reserve::Below(588.0)), "two rows at the top lend the room under them, less a gap");
        assert_eq!(at(Natural::tall(300.0)), Some(Reserve::Below(488.0)), "a race of few rows lends the room under it");
        assert_eq!(at(Natural::size(1000.0, 520.0)), Some(Reserve::Beside(588.0)), "where both sides have a third, the side holding the larger chart at its aspect wins, never a shallow strip");
        assert_eq!(at(Natural::size(1000.0, 300.0).growing(true).every(Some(2000.0))), Some(Reserve::Below(488.0)), "a Top that cannot show every row keeps its Top and lends the room under it");
        assert_eq!(at(Natural::size(700.0, 300.0).growing(true).every(Some(600.0))), Some(Reserve::Beside(888.0)), "a Top whose every row fits shows them all and lends only the room beside it");
        assert_eq!(at(Natural::size(1300.0, 300.0).growing(true).every(Some(600.0))), None, "and with no third beside it lends nothing, so every row shows");
        assert_eq!(at(Natural::size(1100.0, 540.0)), None, "less than a third either way keeps it");
        assert_eq!(at(Natural::size(300.0, 700.0)), Some(Reserve::Beside(1288.0)), "a tall narrow list lends the room beside it");
        assert_eq!(at(Natural::size(1060.0, 700.0)), Some(Reserve::Beside(528.0)), "a third of the width beside capped bars goes to the companion");
        assert_eq!(at(Natural::size(1100.0, 750.0)), None, "content that fills two thirds of the body both ways keeps it");
        assert_eq!(at(Natural::FILLS), Some(Reserve::Below(394.0)), "a chart grows with any room, so it shares the body with its companion half and half");
        assert_eq!(at(Natural::chart(0.66)), Some(Reserve::Below(394.0)), "a chart held to its aspect still gives its companion half a short window");
        let tall = scene_marks::Rect::new(0.0, 0.0, 1600.0, 3000.0);
        assert_eq!(Reserve::for_companion(tall, Natural::chart(0.66), (12.0, 1.0 / 3.0), 0.66), Some(Reserve::Below(1932.0)), "in a tall window the chart stops at its aspect and the companion takes the rest");
        let (body, band) = Reserve::Below(588.0).split(whole);
        assert_eq!((body, band), (scene_marks::Rect::new(0.0, 0.0, 1600.0, 212.0), scene_marks::Rect::new(0.0, 212.0, 1600.0, 800.0)), "the widget keeps the top and the companion takes the band under it");
        let (body, band) = Reserve::Beside(1288.0).split(whole);
        assert_eq!((body, band), (scene_marks::Rect::new(0.0, 0.0, 312.0, 800.0), scene_marks::Rect::new(312.0, 0.0, 1600.0, 800.0)));
    }

    #[test]
    fn expanded_content_grows_to_fill_its_room_up_to_a_ceiling() {
        let grow = Grow { most: 1.5, list: 1.3, chart: 1.2, step: 0.05, shared: 1.5 };
        let room = (1600.0, 800.0);
        let by = |natural: Natural| (grow.by(natural, room) * 100.0).round() / 100.0;
        assert_eq!(by(Natural::size(1000.0, 200.0)), 1.5, "a short block grows to the ceiling, never past it");
        assert_eq!(by(Natural::size(1200.0, 700.0)), 1.1, "a block nearly filling its room grows until one side meets the room, in whole steps");
        assert_eq!(by(Natural::size(1700.0, 300.0)), 1.0, "a block wider than its room never shrinks below its own size");
        assert_eq!(by(Natural::tall(300.0)), 1.5, "a race across the width grows by its height");
        assert_eq!(by(Natural::size(600.0, 2400.0)), 1.3, "a list that scrolls anyway grows by its width, to the list ceiling");
        assert_eq!(by(Natural::size(600.0, 300.0).growing(true).every(Some(3000.0))), 1.3, "a Top that cannot show every row grows only to the list ceiling");
        assert_eq!(by(Natural::size(600.0, 300.0).growing(true).every(Some(700.0))), 1.1, "a Top whose every row fits grows until they meet the room");
        assert_eq!(by(Natural::size(600.0, 200.0).growing(true).every(Some(300.0))), 1.5, "a list that shows every row has no more rows to trade for size, so it grows like any short block; a plate shared with a pane holds it to the shared ceiling instead");
        assert_eq!(by(Natural::size(600.0, 790.0).scrolling(true)), 1.5, "a list that already fills the height grows by its width as far as its text grows and scrolls, rather than staying tile-sized beside its siblings");
        assert_eq!(by(Natural::size(600.0, 790.0)), 1.0, "content that cannot scroll keeps to the room it fits");
        assert_eq!(by(Natural::chart(0.66)), 1.2, "a chart that fills is lifted by the chart ratio");
        assert_eq!(Grow::NONE.by(Natural::size(100.0, 100.0), room), 1.0, "no grow leaves everything at its size");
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
        let details = Details { width: 360.0, least: (280.0, 140.0), lines: 3, wants: 140.0 };
        let room = Room { area: (1600.0, 880.0), column_least: 560.0, aspect: 0.66, lends: false, details: None, gap: 12.0, companion: 1.0 / 3.0, grow: Grow::NONE };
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
        assert_eq!(at(Some(Natural::size(1100.0, 700.0)), lent), Plate::Read(1496.0, 360.0), "content filling the area for a companion lies centred with its reading beside it");
        let own = Room { details: Some(details), ..room };
        assert_eq!(at(Some(Natural::size(700.0, 300.0).growing(true)), own), Plate::Read(1096.0, 360.0), "a table and its reading lie in one centred column, never at the left of an empty page");
        assert_eq!(Plate::Read(1096.0, 360.0).reserve(), Some((Reserve::Beside(360.0), Pane::Details)), "the reading takes its own width beside the table");
        assert_eq!(at(Some(Natural::tall(300.0)), own), Plate::Pane(Reserve::Below(488.0), Pane::Details), "a race across the width docks it below its rows");
        assert_eq!(at(Some(Natural::FILLS), own), Plate::Pane(Reserve::Beside(360.0), Pane::Details), "a chart gives a reading column beside it");
        assert_eq!(at(Some(Natural::size(1400.0, 700.0).growing(true)), own), Plate::Column(1424.0), "content that leaves no room for a reading is centred");
        assert_eq!(at(None, own), Plate::Whole, "a body that says nothing has no reading");
        assert!(details.holds(3) && !details.holds(2), "a reading of fewer than three lines docks nothing, so the room goes to the content");
        let grown = Room { details: Some(details.reading(9)), grow: Grow { most: 2.4, list: 1.4, chart: 1.3, step: 0.05, shared: 2.0 }, ..room };
        let Some(Plate::Pane(Reserve::Below(spare), Pane::Details)) = Some(at(Some(Natural::tall(280.0)), grown)) else { panic!("a long reading docks below: {:?}", at(Some(Natural::tall(280.0)), grown)) };
        assert!(spare >= details.reading(9).wants, "a reading of nine lines keeps room for all nine, the content growing less to give it: {spare}");
    }
}

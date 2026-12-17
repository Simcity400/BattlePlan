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
            if natural.scrolls { fitted.max(across.min(self.list)) } else { fitted }
        };
        let step = if self.step > 0.0 { self.step } else { 1.0 };
        if grown.is_finite() { ((grown / step + f32::EPSILON.sqrt()).floor() * step).max(1.0) } else { 1.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub area: (f32, f32),
    pub column_least: f32,
    pub details: Option<Details>,
    pub gap: f32,
    pub grow: Grow,
}

impl Room {
    pub fn of(area: (f32, f32), gap: f32, styles: &scene_style::FamilyStyles) -> Self {
        Self { area, column_least: styles.frame.tile_width, details: Some(Details::of(&styles.details)), gap, grow: Grow::of(&styles.frame) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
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
    let base = natural;
    let natural = natural.at(grow);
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
    docked().or_else(column).unwrap_or(Plate::Whole)
}

pub fn stack_least(styles: &scene_style::FamilyStyles) -> f32 {
    styles.chrome.stack_least_height
}

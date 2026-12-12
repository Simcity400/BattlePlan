use scene_style::FrameStyle;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Natural {
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub typed: bool,
}

impl Natural {
    pub const FILLS: Natural = Natural { width: None, height: None, typed: false };

    pub fn size(width: f32, height: f32) -> Self {
        Self { width: Some(width), height: Some(height), typed: false }
    }

    pub fn tall(height: f32) -> Self {
        Self { width: None, height: Some(height), typed: false }
    }

    pub fn wide(width: f32) -> Self {
        Self { width: Some(width), height: None, typed: false }
    }

    pub fn at(self, factor: f32) -> Self {
        Self { width: self.width.map(|w| w * factor), height: self.height.map(|h| h * factor), ..self }
    }

    pub fn typed(self) -> Self {
        Self { typed: true, ..self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    pub max: f32,
    pub step: f32,
    pub chart_max: f32,
    pub chart_power: f32,
    pub tile: (f32, f32),
    pub kept: usize,
    pub spread: f32,
    pub title: scene_style::TypeRole,
    pub type_title: f32,
    pub column: f32,
    pub stop: f32,
}

impl Rules {
    pub fn of(frame: &FrameStyle) -> Self {
        Self { max: frame.fit_max_ratio, step: frame.fit_step_ratio, chart_max: frame.fit_chart_max_ratio, chart_power: frame.fit_chart_power_ratio, tile: (frame.fit_tile_width, frame.fit_tile_height), kept: frame.fit_kept_count as usize, spread: frame.fit_spread_ratio, title: frame.title_font, type_title: frame.fit_type_title_ratio, column: frame.column_max_width, stop: f32::INFINITY }
    }

    pub fn typed_by(self, type_scale: &scene_style::TypeScale) -> Self {
        let body = type_scale.get(scene_style::TypeRole::Body).size;
        let stop = if body > 0.0 { type_scale.get(self.title).size * self.type_title / body } else { f32::INFINITY };
        Self { stop: stop.max(1.0), ..self }
    }

    pub fn ideal(&self, natural: Natural, room: (f32, f32)) -> f32 {
        let fills = natural.width.is_none() && natural.height.is_none();
        let curve = |room: f32, tile: f32| if tile > 0.0 { (room / tile).max(1.0).powf(self.chart_power).min(self.chart_max) } else { 1.0 };
        let axis = |room: f32, need: Option<f32>, tile: f32| match need {
            Some(need) if need > room => curve(room, tile),
            Some(need) if need > 0.0 => room / need,
            Some(_) => self.max,
            None if fills => curve(room, tile),
            None if tile > 0.0 => room / tile,
            None => 1.0,
        };
        let wide = match natural.width {
            Some(need) if natural.typed && need > 0.0 && need <= room.0 => (room.0 / need).min(self.stop),
            need => axis(room.0, need, self.tile.0),
        };
        let ideal = wide.min(axis(room.1, natural.height, self.tile.1)).min(self.max);
        if ideal.is_finite() { ideal.max(1.0) } else { 1.0 }
    }

    pub fn column(&self, width: f32, natural: Option<Natural>) -> Option<f32> {
        (width > self.column && natural.is_some_and(|n| n.width.is_some())).then_some(self.column)
    }

    pub fn quantised(&self, factor: f32) -> f32 {
        if !(self.step > 0.0) || !factor.is_finite() {
            return 1.0;
        }
        let steps = ((factor - 1.0) / self.step).floor().max(0.0);
        1.0 + steps * self.step
    }

    pub fn grow(&self, base: f32, extent: f32, lines: usize, room: f32) -> f32 {
        if lines == 0 || !(base > 0.0) || extent >= room {
            return 0.0;
        }
        ((room - extent) / lines as f32).min(base * (self.spread - 1.0)).floor().max(0.0)
    }

    pub fn next(&self, current: f32, ideal: f32) -> f32 {
        if ideal < current {
            return self.quantised(ideal);
        }
        let up = self.quantised(ideal - f32::midpoint(self.step, 0.0));
        if up > current { up } else { current }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reserve {
    Below(f32),
    Beside(f32),
}

impl Reserve {
    pub fn for_companion(whole: scene_marks::Rect, natural: Natural, fit: f32, gap: f32) -> Option<Self> {
        let spare = |room: f32, need: Option<f32>| need.map(|need| room - need * fit).filter(|&spare| spare > f32::midpoint(room, 0.0)).map(|spare| (spare - gap).floor());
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

pub fn held(cx: &crate::Ctx<'_>) -> bool {
    let rules = Rules::of(&cx.styles.frame);
    let body = cx.tokens.type_scale.get(scene_style::TypeRole::Body).size;
    body * (1.0 + rules.step) >= cx.tokens.type_scale.get(rules.title).size
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rest {
    room: (f32, f32),
    natural: Natural,
}

pub struct Solve {
    rules: Rules,
    room: (f32, f32),
    rest: Option<Rest>,
    ceiling: f32,
}

impl Solve {
    pub fn new(rules: Rules, room: (f32, f32), rest: Option<Rest>) -> Self {
        Self { rules, room, rest, ceiling: f32::INFINITY }
    }

    pub fn next(&mut self, current: f32, natural: Natural) -> f32 {
        if self.rest == Some(Rest { room: self.room, natural }) {
            return current;
        }
        let solved = self.rules.next(current, self.rules.ideal(natural, self.room));
        if solved < current {
            self.ceiling = self.ceiling.min(current);
        }
        if solved >= self.ceiling { current } else { solved }
    }

    pub fn rest(&self, natural: Option<Natural>) -> Option<Rest> {
        natural.map(|natural| Rest { room: self.room, natural })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: Rules = Rules { max: 2.0, step: 0.0625, chart_max: 1.5, chart_power: 0.5, tile: (500.0, 250.0), kept: 3, spread: 1.5, title: scene_style::TypeRole::Title, type_title: 1.5, column: 2400.0, stop: 1.75 };

    #[test]
    fn content_scales_to_the_tighter_axis_up_to_the_ceiling_and_never_below_one() {
        assert_eq!(RULES.ideal(Natural::size(400.0, 200.0), (600.0, 500.0)), 1.5, "width is the tighter axis");
        assert_eq!(RULES.ideal(Natural::size(400.0, 200.0), (1000.0, 300.0)), 1.5, "height is the tighter axis");
        assert_eq!(RULES.ideal(Natural::size(100.0, 50.0), (1600.0, 900.0)), 2.0, "sparse content stops at the ceiling");
        assert_eq!(RULES.ideal(Natural::size(800.0, 200.0), (450.0, 900.0)), 1.0, "content that overflows a tile keeps one");
        assert!((RULES.ideal(Natural::size(300.0, 4000.0), (1000.0, 500.0)) - 2f32.sqrt()).abs() < 1e-5, "a list that already scrolls takes the chart curve");
    }

    #[test]
    fn content_that_fills_any_frame_takes_the_gentler_curve_from_the_tile() {
        assert_eq!(RULES.ideal(Natural::FILLS, (500.0, 250.0)), 1.0, "a default tile is unscaled");
        assert_eq!(RULES.ideal(Natural::FILLS, (400.0, 900.0)), 1.0, "a frame narrower than the tile is unscaled");
        assert!((RULES.ideal(Natural::FILLS, (1000.0, 500.0)) - 2f32.sqrt()).abs() < 1e-5, "twice the tile grows by the curve, not twice");
        assert_eq!(RULES.ideal(Natural::FILLS, (5000.0, 2500.0)), 1.5, "the chart ceiling holds");
        assert_eq!(RULES.ideal(Natural::tall(100.0), (750.0, 800.0)), 1.5, "a few lanes take the tile's width as their own");
        assert_eq!(RULES.ideal(Natural::tall(100.0), (1600.0, 900.0)), 2.0, "a few lanes in a page reach the ceiling, not the chart curve");
    }

    #[test]
    fn a_factor_never_hides_what_one_shows() {
        for (w, h) in [(300.0, 120.0), (640.0, 233.0), (1234.0, 77.0), (90.0, 400.0)] {
            let natural = Natural::size(w, h);
            for room in [(640.0, 360.0), (1660.0, 870.0), (700.0, 190.0), (555.0, 260.0), (2400.0, 1300.0)] {
                let mut factor = 1.0;
                for _ in 0..4 {
                    factor = RULES.next(factor, RULES.ideal(natural, room));
                }
                let at = natural.at(factor);
                let fits_at_one = w <= room.0 && h <= room.1;
                assert!(factor >= 1.0);
                if fits_at_one {
                    assert!(at.width.unwrap() <= room.0 + 1e-3 && at.height.unwrap() <= room.1 + 1e-3, "{natural:?} at {factor} overflows {room:?}");
                } else {
                    assert!(factor <= RULES.chart_max, "{natural:?} overflowing {room:?} grows no more than a chart: {factor}");
                    let fitting_axis = |need: f32, room: f32| need > room || need * factor <= room + 1e-3;
                    assert!(fitting_axis(w, room.0) && fitting_axis(h, room.1), "{natural:?} at {factor} cuts an axis that fit at one in {room:?}");
                }
            }
        }
    }

    #[test]
    fn a_typed_width_grows_no_further_than_its_type_and_every_other_size_keeps_its_factor() {
        let sparse = Natural::size(400.0, 40.0);
        assert_eq!(RULES.ideal(sparse, (1600.0, 900.0)), 2.0, "a sparse block that is not typed still reaches the ceiling");
        assert_eq!(RULES.ideal(sparse.typed(), (1600.0, 900.0)), RULES.stop, "columns of text stop where their type stops, so the page gains no gaps between them");
        assert_eq!(RULES.ideal(Natural::size(400.0, 600.0).typed(), (1600.0, 900.0)), 1.5, "a table its height holds back keeps the height's factor");
        assert_eq!(RULES.ideal(sparse.typed(), (500.0, 300.0)), 1.25, "below the stop a tile scales as it did");
        assert!((RULES.ideal(Natural::size(400.0, 4000.0).typed(), (1600.0, 900.0)) - (1600.0f32 / 500.0).powf(0.5).min(1.5)).abs() < 1e-5, "a typed list that scrolls keeps the chart curve");
    }

    #[test]
    fn a_body_its_content_leaves_mostly_empty_lends_the_room_to_a_companion_below_or_beside() {
        let whole = scene_marks::Rect::new(0.0, 0.0, 1600.0, 800.0);
        let at = |natural: Natural, fit: f32| Reserve::for_companion(whole, natural, fit, 12.0);
        assert_eq!(at(Natural::size(900.0, 100.0), 2.0), Some(Reserve::Below(588.0)), "two rows at the top lend the room under them, less a gap");
        assert_eq!(at(Natural::tall(300.0), 1.0), Some(Reserve::Below(488.0)), "a race of few rows lends the room under it");
        assert_eq!(at(Natural::size(300.0, 700.0), 1.0), Some(Reserve::Beside(1288.0)), "a tall narrow list lends the room beside it");
        assert_eq!(at(Natural::size(1000.0, 500.0), 1.5), None, "content that fills most of the body keeps it");
        assert_eq!(at(Natural::FILLS, 1.0), None, "a chart fills its body");
        let (body, band) = Reserve::Below(588.0).split(whole);
        assert_eq!((body, band), (scene_marks::Rect::new(0.0, 0.0, 1600.0, 212.0), scene_marks::Rect::new(0.0, 212.0, 1600.0, 800.0)), "the widget keeps the top and the companion takes the band under it");
        let (body, band) = Reserve::Beside(1288.0).split(whole);
        assert_eq!((body, band), (scene_marks::Rect::new(0.0, 0.0, 312.0, 800.0), scene_marks::Rect::new(312.0, 0.0, 1600.0, 800.0)));
    }

    #[test]
    fn rows_spread_into_spare_height_up_to_the_spread_ratio_and_never_shrink() {
        assert_eq!(RULES.grow(20.0, 200.0, 10, 260.0), 6.0, "rows take the spare height evenly");
        assert_eq!(RULES.grow(20.0, 200.0, 10, 900.0), 10.0, "and stop at the spread ratio");
        assert_eq!(RULES.grow(20.0, 400.0, 20, 300.0), 0.0, "a list that scrolls keeps its pitch");
        let mut tops = vec![(0.0, 20.0), (20.0, 20.0), (40.0, 0.0), (40.0, 20.0)];
        let grown = crate::list::tightened(&mut tops, -6.0);
        assert_eq!(tops, vec![(0.0, 26.0), (26.0, 26.0), (52.0, 0.0), (52.0, 26.0)], "a negative trim grows each shown row and keeps folded ones shut");
        assert_eq!(grown, -18.0);
    }

    #[test]
    fn the_factor_moves_in_steps_and_holds_against_a_hair_of_change() {
        assert_eq!(RULES.quantised(1.38), 1.375);
        assert_eq!(RULES.quantised(1.374), 1.3125);
        assert_eq!(RULES.quantised(0.8), 1.0);
        let held = RULES.next(1.0, 1.4);
        assert_eq!(held, 1.3125, "growing leaves half a step of slack");
        assert_eq!(RULES.next(held, 1.33), held, "a slightly wider figure keeps the factor");
        assert_eq!(RULES.next(held, 1.36), held, "less than a step and a half of room keeps the factor");
        assert_eq!(RULES.next(held, 1.30), 1.25, "content that no longer fits shrinks at once");
        for wobble in [1.29, 1.31, 1.29, 1.31, 1.29] {
            let at = RULES.next(1.25, wobble);
            assert!(at == 1.25 || wobble < 1.25, "a wobble around one step does not flip the factor: {wobble} -> {at}");
        }
    }
}

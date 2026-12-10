use scene_style::FrameStyle;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Natural {
    pub width: Option<f32>,
    pub height: Option<f32>,
}

impl Natural {
    pub const FILLS: Natural = Natural { width: None, height: None };

    pub fn size(width: f32, height: f32) -> Self {
        Self { width: Some(width), height: Some(height) }
    }

    pub fn tall(height: f32) -> Self {
        Self { width: None, height: Some(height) }
    }

    pub fn wide(width: f32) -> Self {
        Self { width: Some(width), height: None }
    }

    pub fn at(self, factor: f32) -> Self {
        Self { width: self.width.map(|w| w * factor), height: self.height.map(|h| h * factor) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    pub max: f32,
    pub step: f32,
    pub chart_max: f32,
    pub chart_power: f32,
    pub tile: (f32, f32),
}

impl Rules {
    pub fn of(frame: &FrameStyle) -> Self {
        Self { max: frame.fit_max_ratio, step: frame.fit_step_ratio, chart_max: frame.fit_chart_max_ratio, chart_power: frame.fit_chart_power_ratio, tile: (frame.fit_tile_width, frame.fit_tile_height) }
    }

    pub fn ideal(&self, natural: Natural, room: (f32, f32)) -> f32 {
        let axis = |room: f32, need: Option<f32>, tile: f32| match need {
            Some(need) if need > 0.0 => room / need,
            Some(_) => self.max,
            None if tile > 0.0 => (room / tile).max(1.0).powf(self.chart_power).min(self.chart_max),
            None => 1.0,
        };
        let ideal = axis(room.0, natural.width, self.tile.0).min(axis(room.1, natural.height, self.tile.1)).min(self.max);
        if ideal.is_finite() { ideal.max(1.0) } else { 1.0 }
    }

    pub fn quantised(&self, factor: f32) -> f32 {
        if !(self.step > 0.0) || !factor.is_finite() {
            return 1.0;
        }
        let steps = ((factor - 1.0) / self.step + 1e-3).floor().max(0.0);
        1.0 + steps * self.step
    }

    pub fn next(&self, current: f32, ideal: f32) -> f32 {
        if ideal < current {
            return self.quantised(ideal);
        }
        let up = self.quantised(ideal - self.step * 0.5);
        if up > current { up } else { current }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: Rules = Rules { max: 2.0, step: 0.0625, chart_max: 1.5, chart_power: 0.5, tile: (500.0, 250.0) };

    #[test]
    fn content_scales_to_the_tighter_axis_up_to_the_ceiling_and_never_below_one() {
        assert_eq!(RULES.ideal(Natural::size(400.0, 200.0), (600.0, 500.0)), 1.5, "width is the tighter axis");
        assert_eq!(RULES.ideal(Natural::size(400.0, 200.0), (1000.0, 300.0)), 1.5, "height is the tighter axis");
        assert_eq!(RULES.ideal(Natural::size(100.0, 50.0), (1600.0, 900.0)), 2.0, "sparse content stops at the ceiling");
        assert_eq!(RULES.ideal(Natural::size(800.0, 200.0), (600.0, 900.0)), 1.0, "content that overflows at one keeps one");
    }

    #[test]
    fn content_that_fills_any_frame_takes_the_gentler_curve_from_the_tile() {
        assert_eq!(RULES.ideal(Natural::FILLS, (500.0, 250.0)), 1.0, "a default tile is unscaled");
        assert_eq!(RULES.ideal(Natural::FILLS, (400.0, 900.0)), 1.0, "a frame narrower than the tile is unscaled");
        assert!((RULES.ideal(Natural::FILLS, (1000.0, 500.0)) - 2f32.sqrt()).abs() < 1e-5, "twice the tile grows by the curve, not twice");
        assert_eq!(RULES.ideal(Natural::FILLS, (5000.0, 2500.0)), 1.5, "the chart ceiling holds");
        let lanes = Natural::tall(100.0);
        assert!((RULES.ideal(lanes, (1000.0, 800.0)) - 2f32.sqrt()).abs() < 1e-5, "a flexible width bounds a few lanes by the curve");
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
                    assert_eq!(factor, 1.0, "{natural:?} overflowing {room:?} keeps one");
                }
            }
        }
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

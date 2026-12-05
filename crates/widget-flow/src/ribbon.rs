use scene_marks::{BandEdges, Rect, Tween};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ends {
    pub a: f32,
    pub b: f32,
    pub width: f32,
}

impl Ends {
    pub fn edges(&self) -> BandEdges {
        BandEdges { a0: self.a, a1: self.a + self.width, b0: self.b, b1: self.b + self.width }
    }

    pub fn below(&self, width: f32) -> Ends {
        Ends { a: self.a + self.width, b: self.b + self.width, width }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    pub x0: f32,
    pub x1: f32,
    pub curvature: f32,
}

impl Curve {
    pub fn x(&self) -> (f32, f32) {
        (self.x0, self.x1)
    }

    pub fn tween(&self, now: &Ends, then: Option<&Ends>) -> Tween<BandEdges> {
        Tween::new(now.edges(), then.unwrap_or(now).edges())
    }

    pub fn bounds(&self, at: &Ends) -> Rect {
        let (lo, hi) = at.edges().span();
        Rect::new(self.x0.min(self.x1), lo, self.x0.max(self.x1), hi)
    }
}

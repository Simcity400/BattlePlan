use scene_marks::{BandEdges, Point, Rect, Tween};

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

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Rect(Tween<Rect>),
    Band { x: (f32, f32), edges: Tween<BandEdges>, curvature: f32 },
}

impl Hit {
    pub fn bounds(&self) -> Rect {
        match self {
            Hit::Rect(r) => r.from,
            Hit::Band { x, edges, .. } => {
                let (lo, hi) = edges.from.span();
                Rect::new(x.0.min(x.1), lo, x.0.max(x.1), hi)
            }
        }
    }

    pub fn inside(&self) -> Point {
        match self {
            Hit::Rect(r) => r.from.centre(),
            Hit::Band { x, edges, curvature } => {
                let (top, bottom) = edges.from.at(f32::midpoint(0.0, 1.0), *curvature);
                Point::new(f32::midpoint(x.0, x.1), f32::midpoint(top, bottom))
            }
        }
    }
}

impl Curve {
    pub fn x(&self) -> (f32, f32) {
        (self.x0, self.x1)
    }

    pub fn tween(&self, now: &Ends, then: Option<&Ends>) -> Tween<BandEdges> {
        Tween::new(now.edges(), then.unwrap_or(now).edges())
    }

    pub fn hit(&self, now: &Ends, then: Option<&Ends>) -> Hit {
        Hit::Band { x: self.x(), edges: self.tween(now, then), curvature: self.curvature }
    }
}

use scene_marks::{Rect, };
use scene_style::Material;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plate {
    pub id: u64,
    pub rect: Rect,
    pub material: Material,
}

impl Plate {
    pub fn from_points(id: u64, [x0, y0, x1, y1]: [f32; 4], pixels_per_point: f32, material: Material) -> Self {
        let px = |v: f32| (v * pixels_per_point).round();
        Plate { id, rect: Rect::new(px(x0), px(y0), px(x1), px(y1)), material }
    }
}



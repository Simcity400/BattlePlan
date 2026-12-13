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
    wide(frame, width) && tall(frame, height)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reserve {
    Below(f32),
    Beside(f32),
}

impl Reserve {
    pub fn for_companion(whole: scene_marks::Rect, natural: Natural, gap: f32) -> Option<Self> {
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
        assert_eq!(at(Natural::FILLS), None, "a chart fills its body");
        let (body, band) = Reserve::Below(588.0).split(whole);
        assert_eq!((body, band), (scene_marks::Rect::new(0.0, 0.0, 1600.0, 212.0), scene_marks::Rect::new(0.0, 212.0, 1600.0, 800.0)), "the widget keeps the top and the companion takes the band under it");
        let (body, band) = Reserve::Beside(1288.0).split(whole);
        assert_eq!((body, band), (scene_marks::Rect::new(0.0, 0.0, 312.0, 800.0), scene_marks::Rect::new(312.0, 0.0, 1600.0, 800.0)));
    }
}

use scene_marks::Rect;

use crate::Ctx;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Size {
    Tiny,
    Compressed,
    Medium,
    Wide,
}

impl Size {
    pub fn at(width: f32, wide: f32, medium: f32, compressed: f32) -> Self {
        if width >= wide {
            Size::Wide
        } else if width >= medium {
            Size::Medium
        } else if width >= compressed {
            Size::Compressed
        } else {
            Size::Tiny
        }
    }

    fn padded(body: Rect, cx: &Ctx<'_>) -> f32 {
        body.width() + cx.styles.frame.body_pad_x + cx.styles.frame.body_pad_x
    }

    pub fn card(body: Rect, cx: &Ctx<'_>) -> Self {
        let st = &cx.styles.card;
        Self::at(Self::padded(body, cx), st.wide_min, st.medium_min, st.compressed_min)
    }

    pub fn breakdown(body: Rect, cx: &Ctx<'_>) -> Self {
        let st = &cx.styles.breakdown;
        Self::at(Self::padded(body, cx), st.wide_min, st.medium_min, st.compressed_min)
    }

    pub fn lanes(body: Rect, cx: &Ctx<'_>) -> Self {
        let st = &cx.styles.heat_lanes;
        Self::at(Self::padded(body, cx), st.wide_min, st.medium_min, st.compressed_min)
    }

    pub fn named(self) -> bool {
        self >= Size::Medium
    }

    pub fn compact(self) -> bool {
        self < Size::Wide
    }

    pub fn stacked(self) -> bool {
        self <= Size::Compressed
    }
}

use scene_marks::Rect;

use crate::model::{Codec, CodecError, Reader, Writer};

pub const OPTION: &str = "legend";
pub const TOP: &str = "top";
pub const BOTTOM: &str = "bottom";
pub const SIDE: &str = "side";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LegendAt {
    #[default]
    Top,
    Bottom,
    Side,
}

const ALL: [LegendAt; 3] = [LegendAt::Top, LegendAt::Bottom, LegendAt::Side];

impl LegendAt {
    pub fn of(choice: &str) -> Self {
        match choice {
            BOTTOM => LegendAt::Bottom,
            SIDE => LegendAt::Side,
            _ => LegendAt::Top,
        }
    }

    pub fn shown(self, wide: bool) -> Self {
        if self == LegendAt::Side && !wide { LegendAt::Top } else { self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Split {
    pub legend: Rect,
    pub plot: Rect,
    pub at: LegendAt,
}

pub fn split(body: Rect, at: LegendAt, wide: bool, band: f32, side: f32, gap: f32) -> Split {
    let at = at.shown(wide);
    let clamp = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
    match at {
        LegendAt::Top => {
            let y = (body.y0 + clamp(band)).min(body.y1);
            Split { legend: Rect::new(body.x0, body.y0, body.x1, y), plot: Rect::new(body.x0, (y + gap).min(body.y1), body.x1, body.y1), at }
        }
        LegendAt::Bottom => {
            let y = (body.y1 - clamp(band)).max(body.y0);
            Split { legend: Rect::new(body.x0, y, body.x1, body.y1), plot: Rect::new(body.x0, body.y0, body.x1, (y - gap).max(body.y0)), at }
        }
        LegendAt::Side => {
            let x = (body.x1 - clamp(side)).max(body.x0);
            Split { legend: Rect::new(x, body.y0, body.x1, body.y1), plot: Rect::new(body.x0, body.y0, (x - gap).max(body.x0), body.y1), at }
        }
    }
}

impl Codec for LegendAt {
    fn encode(&self, w: &mut Writer) {
        w.u8(ALL.iter().position(|a| a == self).and_then(|i| u8::try_from(i).ok()).unwrap_or(0));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let t = r.u8()?;
        ALL.get(usize::from(t)).copied().ok_or(CodecError::BadTag(t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_holds_only_on_wide_widgets_and_each_place_keeps_the_legend_clear_of_the_plot() {
        let body = Rect::new(0.0, 0.0, 400.0, 200.0);
        let top = split(body, LegendAt::Side, false, 20.0, 100.0, 4.0);
        assert_eq!((top.at, top.legend, top.plot), (LegendAt::Top, Rect::new(0.0, 0.0, 400.0, 20.0), Rect::new(0.0, 24.0, 400.0, 200.0)), "Side falls back to Top below wide");
        let side = split(body, LegendAt::Side, true, 20.0, 100.0, 4.0);
        assert_eq!((side.legend, side.plot), (Rect::new(300.0, 0.0, 400.0, 200.0), Rect::new(0.0, 0.0, 296.0, 200.0)));
        let bottom = split(body, LegendAt::Bottom, true, 20.0, 100.0, 4.0);
        assert_eq!((bottom.legend, bottom.plot), (Rect::new(0.0, 180.0, 400.0, 200.0), Rect::new(0.0, 0.0, 400.0, 176.0)));
        assert_eq!([LegendAt::of("top"), LegendAt::of("bottom"), LegendAt::of("side"), LegendAt::of("elsewhere")], [LegendAt::Top, LegendAt::Bottom, LegendAt::Side, LegendAt::Top]);
    }
}

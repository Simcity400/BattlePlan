use crate::scale::Scale;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypeStyle {
    pub size: f32,
    pub line_height: f32,
    pub weight: u16,
    pub tracking: f32,
    pub tabular: bool,
}

impl TypeStyle {
    pub(crate) fn new(size: f32, line: f32, weight: u16, tracking_em: f32, tabular: bool, scale: Scale) -> Self {
        let size = scale.px(size);
        Self { size, line_height: scale.px(line), weight, tracking: tracking_em * size, tabular }
    }
}

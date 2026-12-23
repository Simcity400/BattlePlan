


pub(crate) const SLOPE_NUMERATOR: f32 = 255.0;
use viewer_gpu::gradient_math::FieldDefines;

pub(crate) const ALPHA_BIAS: i32 = 8;
pub const GRID_CELL: u32 = 16;
pub const RADIUS_MULTIPLIER: f32 = 3.0;
pub(crate) const DEFAULT_REGION_OPACITY: u8 = 255;
pub const NO_REGION: u32 = 0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LayerKind {
    Country,
    Fixed(f32),
}

impl LayerKind {
    pub fn thickness(self, area_pixels: u64, field: &FieldDefines) -> f32 {
        match self {
            LayerKind::Country => country_thickness(area_pixels, field),
            LayerKind::Fixed(thickness) => thickness,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RegionStyle {
    pub alpha: u8,
    pub pulse: bool,
    pub fill: f32,
    pub thickness: Option<f32>,
}

impl RegionStyle {
    pub const fn plain(alpha: u8) -> Self {
        Self {
            alpha,
            pulse: false,
            fill: 1.0,
            thickness: None,
        }
    }
}


use map_display_data::landscape::Attributes;

pub struct Layer<'a> {
    pub kind: LayerKind,
    pub field: &'a FieldDefines,
    pub region_of: &'a [u32],
    pub region_color: &'a dyn Fn(u32) -> [u8; 3],
    pub region_attributes: Option<&'a dyn Fn(u32) -> Attributes>,
    pub region_opacity: u8,
    pub region_style: Option<&'a dyn Fn(u32) -> RegionStyle>,
    pub no_region_color: [u8; 3],
}

impl<'a> Layer<'a> {
    pub fn new(
        kind: LayerKind,
        region_of: &'a [u32],
        region_color: &'a dyn Fn(u32) -> [u8; 3],
        field: &'a FieldDefines,
    ) -> Self {
        Self {
            kind,
            field,
            region_of,
            region_color,
            region_attributes: None,
            region_opacity: DEFAULT_REGION_OPACITY,
            region_style: None,
            no_region_color: [0, 0, 0],
        }
    }

    pub fn style(&self, key: u32) -> RegionStyle {
        self.region_style
            .map_or(RegionStyle::plain(self.region_opacity), |style| style(key))
    }

    pub fn thickness(&self, key: u32, area_pixels: u64) -> f32 {
        self.region_style
            .and_then(|style| style(key).thickness)
            .unwrap_or_else(|| self.kind.thickness(area_pixels, self.field))
    }

    pub fn center(&self, key: u32) -> f32 {
        if self.style(key).thickness.is_some() {
            0.0
        } else {
            self.field.center
        }
    }
}



pub fn country_thickness(area_pixels: u64, field: &FieldDefines) -> f32 {
    let [low, high] = field.country_area.map(f64::from);
    let [thin, thick] = field.country_thickness;
    let fraction = (((area_pixels as f64) - low) / (high - low)).clamp(0.0, 1.0) as f32;
    thin + fraction * (thick - thin)
}

pub fn field_reach(thickness: f32, field: &FieldDefines) -> f32 {
    field.optimization_range.max(field.center + thickness)
}

pub fn field_alpha(distance: f32, thickness: f32, centre: f32) -> u8 {
    if !distance.is_finite() || !thickness.is_finite() || thickness <= 0.0 {
        return 0;
    }
    let value = if centre < distance {
        (255 - ((distance - centre) * (1.0 / thickness) * SLOPE_NUMERATOR) as i32) - centre as i32
    } else {
        255 - ((distance as i32) & 0xff)
    };
    (value - ALPHA_BIAS).clamp(0, 255) as u8
}















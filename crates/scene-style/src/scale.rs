use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale(f32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScaleError(pub f32);

impl fmt::Display for ScaleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "interface scale {} is not a positive number", self.0)
    }
}

impl std::error::Error for ScaleError {}

impl Scale {
    pub const ONE: Scale = Scale(1.0);

    pub fn new(factor: f32) -> Result<Self, ScaleError> {
        if factor.is_finite() && factor > 0.0 { Ok(Self(factor)) } else { Err(ScaleError(factor)) }
    }

    pub fn factor(self) -> f32 {
        self.0
    }

    pub fn px(self, logical: f32) -> f32 {
        logical * self.0
    }

    pub fn device(self, physical: f32) -> f32 {
        physical
    }

    pub fn logical(self, physical: f32) -> f32 {
        physical / self.0
    }

    pub fn snap(self, physical: f32) -> f32 {
        physical.round()
    }

    pub fn hairline_centre(self, physical: f32) -> f32 {
        physical.floor() + 0.5
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Density {
    Compact,
    Normal,
    Comfortable,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ByDensity {
    pub compact: f32,
    pub normal: f32,
    pub comfortable: f32,
}

impl ByDensity {
    pub(crate) fn at(self, scale: Scale) -> Self {
        Self { compact: scale.px(self.compact), normal: scale.px(self.normal), comfortable: scale.px(self.comfortable) }
    }

    pub fn get(self, density: Density) -> f32 {
        match density {
            Density::Compact => self.compact,
            Density::Normal => self.normal,
            Density::Comfortable => self.comfortable,
        }
    }
}

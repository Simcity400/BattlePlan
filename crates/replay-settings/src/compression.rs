#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub level: i32,
}

impl Settings {
    pub const HIGH: Self = Self { level: 19 };
    pub const LOW: Self = Self { level: 7 };
}

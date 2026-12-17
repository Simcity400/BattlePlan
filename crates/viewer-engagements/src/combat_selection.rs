use viewer_runtime::geometry::contains;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    Land(u64),
    Naval(u64),
    NavalResult(u64),
    AirRegion(u32),
    State(u32),
    NavalRegion(u32),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub selection: Selection,
    pub rect: [f32; 4],
    pub layer: u64,
    pub order: usize,
    pub supported: bool,
}
impl Hit {
    pub fn contains(&self, point: [f32; 2]) -> bool {
        contains(self.rect, point)
    }
}

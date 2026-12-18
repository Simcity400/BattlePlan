#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Rva(pub usize);

impl Rva {
    pub const fn after(self, delta: usize) -> Self {
        Self(self.0 + delta)
    }

    pub const fn before(self, delta: usize) -> Self {
        Self(self.0 - delta)
    }
}

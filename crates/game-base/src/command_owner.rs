#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    Country(u32),
    Automatic,
    Unknown,
}

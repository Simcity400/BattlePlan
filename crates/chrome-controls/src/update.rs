use crate::glyph::Icon;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Check,
    Checking,
    Available,
    Downloading(u8),
    Ready,
}

impl Glyph {
    pub fn icon(self) -> Icon {
        match self {
            Glyph::Check | Glyph::Checking => Icon::RefreshCw,
            Glyph::Available | Glyph::Downloading(_) => Icon::Download,
            Glyph::Ready => Icon::Refresh,
        }
    }
}
